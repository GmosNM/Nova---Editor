use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::settings::{ThemeChoice, ThemeOverrides, parse_hex_color};

pub const EXTENSION_API_VERSION: u32 = 2;
pub const SUPPORTED_EXTENSION_API_VERSIONS: &[u32] = &[1, 2];
pub const MAX_MANIFEST_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TEMPLATE_FILES: usize = 64;
pub const MAX_TEMPLATE_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    WorkspaceRead,
    WorkspaceWrite,
    Network,
    Process,
    Ui,
}

impl Capability {
    pub fn label(self) -> &'static str {
        match self {
            Self::WorkspaceRead => "Read workspace files",
            Self::WorkspaceWrite => "Modify workspace files",
            Self::Network => "Network access",
            Self::Process => "Run external programs",
            Self::Ui => "Add commands and UI contributions",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::WorkspaceRead => "Read files inside the open workspace folders. Paths outside the workspace and traversal are blocked.",
            Self::WorkspaceWrite => "Create or overwrite files inside the open workspace folders. Requires workspace trust.",
            Self::Network => "Make HTTP GET requests to hosts on the extension's network allowlist. Requires workspace trust.",
            Self::Process => "Register language servers or formatters that run as separate processes. Requires workspace trust.",
            Self::Ui => "Contribute commands, menus, status bar items, settings, themes, snippets and templates.",
        }
    }

    pub fn requires_workspace_trust(self) -> bool {
        !matches!(self, Self::Ui)
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Contributions {
    pub commands: Vec<CommandContribution>,
    pub keybindings: Vec<KeybindingContribution>,
    pub menus: Vec<MenuContribution>,
    #[serde(default, deserialize_with = "deserialize_configuration_contributions")]
    pub configuration: ConfigurationContribution,
    #[serde(alias = "status_bar")]
    pub status_bar: Vec<StatusBarContribution>,
    pub languages: Vec<LanguageContribution>,
    pub grammars: Vec<GrammarContribution>,
    pub lsp: Vec<LspContribution>,
    pub formatters: Vec<FormatterContribution>,
    #[serde(alias = "external_formatters")]
    pub external_formatters: Vec<ExternalFormatterContribution>,
    pub linters: Vec<LinterContribution>,
    pub themes: Vec<ThemeContribution>,
    #[serde(alias = "icon_themes")]
    pub icon_themes: Vec<IconThemeContribution>,
    pub snippets: Vec<SnippetContribution>,
    #[serde(alias = "workspace_templates")]
    pub workspace_templates: Vec<WorkspaceTemplateContribution>,
    #[serde(alias = "debug_adapters")]
    pub debug_adapters: Vec<DebugAdapterContribution>,
    #[serde(alias = "task_providers")]
    pub task_providers: Vec<TaskProviderContribution>,
}

impl Contributions {
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
            && self.keybindings.is_empty()
            && self.menus.is_empty()
            && self.configuration.properties.is_empty()
            && self.status_bar.is_empty()
            && self.languages.is_empty()
            && self.grammars.is_empty()
            && self.lsp.is_empty()
            && self.formatters.is_empty()
            && self.external_formatters.is_empty()
            && self.linters.is_empty()
            && self.themes.is_empty()
            && self.icon_themes.is_empty()
            && self.snippets.is_empty()
            && self.workspace_templates.is_empty()
            && self.debug_adapters.is_empty()
            && self.task_providers.is_empty()
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct CommandContribution {
    pub command: String,
    pub title: String,
    pub category: String,
    pub shortcut: String,
}

impl CommandContribution {
    pub fn label(&self) -> String {
        if self.category.trim().is_empty() {
            self.title.clone()
        } else {
            format!("{}: {}", self.category, self.title)
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct KeybindingContribution {
    pub command: String,
    pub key: String,
    pub when: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct MenuContribution {
    pub command: String,
    pub menu: String,
    pub group: String,
    pub when: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ConfigurationContribution {
    pub title: String,
    pub properties: BTreeMap<String, ConfigPropertySchema>,
}

fn deserialize_configuration_contributions<'de, D>(
    deserializer: D,
) -> Result<ConfigurationContribution, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Null => Ok(ConfigurationContribution::default()),
        serde_json::Value::Array(items) => {
            let mut merged = ConfigurationContribution::default();
            for item in items {
                let contribution: ConfigurationContribution =
                    serde_json::from_value(item).map_err(serde::de::Error::custom)?;
                if merged.title.trim().is_empty() && !contribution.title.trim().is_empty() {
                    merged.title = contribution.title;
                }
                merged.properties.extend(contribution.properties);
            }
            Ok(merged)
        }
        other => serde_json::from_value(other).map_err(serde::de::Error::custom),
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ConfigPropertySchema {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
    pub default: Option<serde_json::Value>,
    pub description: String,
    #[serde(rename = "enum")]
    pub enum_values: Vec<serde_json::Value>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
}

impl ConfigPropertySchema {
    pub fn allowed_types(&self) -> Vec<&str> {
        if !self.types.is_empty() {
            return self.types.iter().map(String::as_str).collect();
        }
        if self.kind.is_empty() {
            Vec::new()
        } else {
            vec![self.kind.as_str()]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusAlignment {
    #[default]
    Left,
    Right,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct StatusBarContribution {
    pub id: String,
    pub text: String,
    pub tooltip: String,
    pub alignment: StatusAlignment,
    pub command: String,
    pub priority: i32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct BlockCommentContribution {
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LanguageContribution {
    pub id: String,
    pub label: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    #[serde(alias = "line_comment")]
    pub line_comment: Option<String>,
    #[serde(alias = "block_comment")]
    pub block_comment: Option<BlockCommentContribution>,
    #[serde(alias = "tab_size")]
    pub tab_size: Option<usize>,
    #[serde(alias = "indent_size")]
    pub indent_size: Option<usize>,
    #[serde(alias = "indent_style")]
    pub indent_style: Option<String>,
    #[serde(alias = "prefer_tabs")]
    pub prefer_tabs: Option<bool>,
    #[serde(alias = "bracket_pairs")]
    pub bracket_pairs: Option<Vec<(String, String)>>,
    #[serde(alias = "extra_word_chars", alias = "wordChars")]
    pub extra_word_chars: Vec<String>,
    pub formatter: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct GrammarContribution {
    pub language: String,
    #[serde(rename = "scopeName")]
    pub scope_name: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LspContribution {
    pub language: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    #[serde(alias = "language_id")]
    pub language_id: Option<String>,
    #[serde(alias = "file_extensions")]
    pub file_extensions: Vec<String>,
    #[serde(alias = "install_hint")]
    pub install_hint: String,
    #[serde(alias = "install_command")]
    pub install_command: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct FormatterContribution {
    pub language: String,
    pub export: String,
}

impl Default for FormatterContribution {
    fn default() -> Self {
        Self {
            language: String::new(),
            export: "nova_format".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExternalFormatterContribution {
    pub language: String,
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct LinterContribution {
    pub language: String,
    pub export: String,
}

impl Default for LinterContribution {
    fn default() -> Self {
        Self {
            language: String::new(),
            export: "nova_lint".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ThemeContribution {
    pub id: String,
    pub label: String,
    pub base: ThemeChoice,
    pub colors: ThemeOverrides,
}

impl Default for ThemeContribution {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            base: ThemeChoice::Dark,
            colors: ThemeOverrides::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct IconThemeContribution {
    pub id: String,
    pub label: String,
    pub mappings: BTreeMap<String, String>,
    #[serde(alias = "themePath")]
    pub path: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SnippetBody {
    Text(String),
    Lines(Vec<String>),
}

impl SnippetBody {
    pub fn text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Lines(lines) => lines.join("\n"),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct SnippetContribution {
    pub language: String,
    pub prefix: String,
    pub description: String,
    pub body: SnippetBody,
}

impl Default for SnippetBody {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DebugConfigurationContribution {
    pub name: String,
    pub request: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub mode: String,
    pub framework: String,
    pub console: String,
    pub stop_on_entry: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DebugAdapterContribution {
    pub id: String,
    pub label: String,
    pub languages: Vec<String>,
    pub command: String,
    pub args: Vec<String>,
    pub install_hint: String,
    #[serde(alias = "launch_configurations")]
    pub launch_configurations: Vec<DebugConfigurationContribution>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskDefinitionContribution {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub group: String,
    pub problem_matcher: String,
    pub depends_on: Vec<String>,
    pub background: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskProviderContribution {
    pub id: String,
    pub label: String,
    pub languages: Vec<String>,
    pub tasks: Vec<TaskDefinitionContribution>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct WorkspaceTemplateContribution {
    pub id: String,
    pub label: String,
    pub description: String,
    pub files: BTreeMap<String, String>,
    pub folders: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExtensionManifest {
    pub name: String,
    #[serde(alias = "display_name")]
    pub display_name: String,
    pub publisher: String,
    pub version: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
    #[serde(alias = "api_version")]
    pub api_version: u32,
    pub main: Option<String>,
    pub capabilities: Vec<Capability>,
    #[serde(alias = "network_allowlist")]
    pub network_allowlist: Vec<String>,
    #[serde(alias = "activation_events")]
    pub activation_events: Vec<String>,
    #[serde(alias = "categories")]
    pub categories: Vec<String>,
    pub dependencies: BTreeMap<String, String>,
    #[serde(alias = "node_permissions")]
    pub node_permissions: bool,
    pub contributes: Contributions,
}

impl Default for ExtensionManifest {
    fn default() -> Self {
        Self {
            name: String::new(),
            display_name: String::new(),
            publisher: "local".to_owned(),
            version: "0.1.0".to_owned(),
            description: String::new(),
            icon: String::new(),
            screenshots: Vec::new(),
            api_version: EXTENSION_API_VERSION,
            main: None,
            capabilities: Vec::new(),
            network_allowlist: Vec::new(),
            activation_events: Vec::new(),
            categories: Vec::new(),
            dependencies: BTreeMap::new(),
            node_permissions: false,
            contributes: Contributions::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LoadedManifest {
    pub manifest: ExtensionManifest,
    pub warnings: Vec<String>,
}

impl ExtensionManifest {
    pub fn migrate(&mut self) -> bool {
        if self.api_version == 0 {
            self.api_version = EXTENSION_API_VERSION;
            true
        } else {
            false
        }
    }

    pub fn id(&self) -> String {
        let publisher = self.publisher.trim().to_ascii_lowercase();
        let name = self.name.trim().to_ascii_lowercase();
        if publisher.is_empty() {
            name
        } else {
            format!("{publisher}.{name}")
        }
    }

    pub fn display_name(&self) -> String {
        if self.display_name.trim().is_empty() {
            self.name.clone()
        } else {
            self.display_name.clone()
        }
    }

    pub fn has_capability(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    pub fn activation_allowed(&self, workspace_trusted: bool) -> bool {
        workspace_trusted
            || self
                .capabilities
                .iter()
                .all(|capability| !capability.requires_workspace_trust())
    }

    pub fn effective_capabilities(&self, workspace_trusted: bool) -> Vec<Capability> {
        self.capabilities
            .iter()
            .copied()
            .filter(|capability| workspace_trusted || !capability.requires_workspace_trust())
            .collect()
    }

    pub fn validate(&self) -> Vec<String> {
        let mut errors = Vec::new();
        if !valid_identifier(&self.name) {
            errors.push(
                "name must contain only lowercase letters, digits, dots, dashes or underscores"
                    .to_owned(),
            );
        }
        if !self.publisher.trim().is_empty() && !valid_identifier(&self.publisher) {
            errors.push(
                "publisher must contain only letters, digits, dots, dashes or underscores"
                    .to_owned(),
            );
        }
        if parse_version(&self.version).is_none() {
            errors.push(format!(
                "version '{}' is not a valid numeric version (expected x.y.z)",
                self.version
            ));
        }
        if !SUPPORTED_EXTENSION_API_VERSIONS.contains(&self.api_version) {
            errors.push(format!(
                "unsupported extension apiVersion {} (supported: {})",
                self.api_version,
                SUPPORTED_EXTENSION_API_VERSIONS
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(main) = self.main.as_deref() {
            if !safe_relative_path(main) {
                errors.push(format!("main path '{main}' escapes the extension package"));
            }
        }
        if !self.icon.trim().is_empty() && !safe_relative_path(self.icon.trim()) {
            errors.push(format!("icon path '{}' escapes the extension package", self.icon));
        }
        for screenshot in &self.screenshots {
            if !safe_relative_path(screenshot.trim()) {
                errors.push(format!(
                    "screenshot path '{screenshot}' escapes the extension package"
                ));
            }
        }
        for host in &self.network_allowlist {
            if host.trim().is_empty()
                || host.contains(['/', '\\', ' ', '\t'])
                || host.contains('@')
            {
                errors.push(format!("invalid network allowlist host '{host}'"));
            }
        }
        if self.has_capability(Capability::Network) && self.network_allowlist.is_empty() {
            errors.push("network capability requires a non-empty networkAllowlist".to_owned());
        }
        if self.has_capability(Capability::WorkspaceWrite)
            && !self.has_capability(Capability::WorkspaceRead)
        {
            errors.push("workspaceWrite requires workspaceRead".to_owned());
        }
        for command in &self.contributes.commands {
            if command.command.trim().is_empty() || command.title.trim().is_empty() {
                errors.push("commands need a non-empty command id and title".to_owned());
            }
        }
        let mut command_ids = std::collections::BTreeSet::new();
        for command in &self.contributes.commands {
            if !command_ids.insert(command.command.as_str()) {
                errors.push(format!("duplicate command '{}'", command.command));
            }
        }
        for keybinding in &self.contributes.keybindings {
            if keybinding.command.trim().is_empty() || keybinding.key.trim().is_empty() {
                errors.push("keybindings need command and key".to_owned());
            }
            if let Err(error) =
                crate::extensions::context::validate_when_expression(&keybinding.when)
            {
                errors.push(format!(
                    "keybinding '{}' has an invalid when clause: {error}",
                    keybinding.command
                ));
            }
        }
        for menu in &self.contributes.menus {
            if menu.command.trim().is_empty() || menu.menu.trim().is_empty() {
                errors.push("menu contributions need command and menu".to_owned());
            }
            if let Err(error) = crate::extensions::context::validate_when_expression(&menu.when) {
                errors.push(format!(
                    "menu contribution '{}' has an invalid when clause: {error}",
                    menu.command
                ));
            }
        }
        for status in &self.contributes.status_bar {
            if status.id.trim().is_empty() && status.text.trim().is_empty() {
                errors.push("status bar items need an id or text".to_owned());
            }
        }
        for property in self.contributes.configuration.properties.values() {
            let kinds = property.allowed_types();
            for kind in kinds.iter().copied() {
                if !kind.is_empty()
                    && !matches!(
                        kind,
                        "string" | "number" | "integer" | "boolean" | "array" | "object" | "null"
                    )
                {
                    errors.push(format!("unsupported configuration type '{kind}'"));
                }
            }
            if let (Some(min), Some(max)) = (property.minimum, property.maximum)
                && min > max
            {
                errors.push("configuration minimum cannot exceed maximum".to_owned());
            }
            if let Some(default) = &property.default
                && !default.is_null()
                && !kinds.is_empty()
                && !kinds.iter().any(|kind| type_matches(*kind, default))
            {
                errors.push("configuration default does not match its declared type".to_owned());
            }
            if !property.enum_values.is_empty()
                && let Some(default) = &property.default
                && !default.is_null()
                && !property.enum_values.contains(default)
            {
                errors.push("configuration default is not one of the enum values".to_owned());
            }
        }
        for language in &self.contributes.languages {
            if !valid_identifier(&language.id) {
                errors.push(format!("invalid language id '{}'", language.id));
            }
            if let Some(comment) = &language.block_comment
                && (comment.start.is_empty() || comment.end.is_empty())
            {
                errors.push(format!(
                    "language '{}' has an incomplete block comment pair",
                    language.id
                ));
            }
            if language.tab_size.is_some_and(|size| !(1..=16).contains(&size)) {
                errors.push(format!(
                    "language '{}' tab size must be between 1 and 16",
                    language.id
                ));
            }
            if language
                .indent_size
                .is_some_and(|size| !(1..=16).contains(&size))
            {
                errors.push(format!(
                    "language '{}' indent size must be between 1 and 16",
                    language.id
                ));
            }
            if let Some(style) = &language.indent_style
                && !matches!(
                    style.trim().to_ascii_lowercase().as_str(),
                    "braces" | "python" | "shell" | "ruby" | "yaml" | "sql" | "markup" | "none"
                )
            {
                errors.push(format!(
                    "language '{}' indent style must be braces, python, shell, ruby, yaml, sql, markup or none",
                    language.id
                ));
            }
            if let Some(pairs) = &language.bracket_pairs {
                let invalid = pairs.iter().any(|(open, close)| {
                    open.chars().count() != 1
                        || close.chars().count() != 1
                        || open.chars().any(char::is_whitespace)
                        || close.chars().any(char::is_whitespace)
                });
                if invalid {
                    errors.push(format!(
                        "language '{}' bracket pairs must contain single non-whitespace characters",
                        language.id
                    ));
                }
            }
            if language.extra_word_chars.iter().any(|chars| {
                chars.chars().count() != 1
                    || chars.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            }) {
                errors.push(format!(
                    "language '{}' extra word characters must be single non-whitespace characters",
                    language.id
                ));
            }
        }
        for lsp in &self.contributes.lsp {
            if lsp.language.trim().is_empty() || lsp.command.trim().is_empty() {
                errors.push("LSP contributions need language and command".to_owned());
            }
            if lsp.command.contains(['\n', '\r', '\0'])
                || lsp.args.iter().any(|arg| arg.contains('\0'))
                || lsp.install_command.contains(['\n', '\r', '\0'])
            {
                errors.push("LSP command or arguments contain invalid characters".to_owned());
            }
            if lsp
                .language_id
                .as_deref()
                .is_some_and(|id| id.chars().any(|ch| ch.is_whitespace() || ch.is_control()))
            {
                errors.push("LSP languageId must not contain whitespace".to_owned());
            }
        }
        if (!self.contributes.lsp.is_empty() || self.contributes.languages.iter().any(|l| l.formatter.as_deref().is_some_and(|f| !f.eq_ignore_ascii_case("lsp") && !f.eq_ignore_ascii_case("extension"))))
            && !self.has_capability(Capability::Process)
        {
            errors.push(
                "contributing a language server or external formatter requires the process capability"
                    .to_owned(),
            );
        }
        for formatter in &self.contributes.formatters {
            if formatter.language.trim().is_empty() || formatter.export.trim().is_empty() {
                errors.push("formatter contributions need language and export".to_owned());
            }
        }
        for formatter in &self.contributes.external_formatters {
            if formatter.language.trim().is_empty() || formatter.command.trim().is_empty() {
                errors.push("external formatter contributions need language and command".to_owned());
            }
            if formatter.command.contains(['\n', '\r', '\0'])
                || formatter.args.iter().any(|arg| arg.contains('\0'))
            {
                errors.push("external formatter command or arguments contain invalid characters".to_owned());
            }
        }
        if !self.contributes.external_formatters.is_empty()
            && !self.has_capability(Capability::Process)
        {
            errors.push("contributing an external formatter requires the process capability".to_owned());
        }
        for linter in &self.contributes.linters {
            if linter.language.trim().is_empty() || linter.export.trim().is_empty() {
                errors.push("linter contributions need language and export".to_owned());
            }
        }
        for grammar in &self.contributes.grammars {
            if grammar.language.trim().is_empty() || grammar.path.trim().is_empty() {
                errors.push("grammar contributions need language and path".to_owned());
            } else if !safe_relative_path(&grammar.path) {
                errors.push(format!("grammar path '{}' escapes the package", grammar.path));
            }
        }
        for theme in &self.contributes.themes {
            if theme.id.trim().is_empty() {
                errors.push("theme contributions need an id".to_owned());
            }
            if let Some(error) = validate_theme_colors(&theme.colors) {
                errors.push(format!("theme '{}': {error}", theme.id));
            }
        }
        for icon_theme in &self.contributes.icon_themes {
            if icon_theme.id.trim().is_empty() {
                errors.push("icon theme contributions need an id".to_owned());
            }
            if !icon_theme.path.trim().is_empty() && !safe_relative_path(&icon_theme.path) {
                errors.push(format!(
                    "icon theme '{}' path '{}' escapes the package",
                    icon_theme.id, icon_theme.path
                ));
            }
            for (pattern, icon) in &icon_theme.mappings {
                if pattern.trim().is_empty() || icon.trim().is_empty() {
                    errors.push(format!(
                        "icon theme '{}' has an empty mapping",
                        icon_theme.id
                    ));
                } else if icon.chars().count() > 4 || icon.chars().any(char::is_control) {
                    errors.push(format!(
                        "icon theme '{}' icon '{}' must be at most 4 printable characters",
                        icon_theme.id, icon
                    ));
                }
            }
        }
        for snippet in &self.contributes.snippets {
            if snippet.prefix.trim().is_empty() {
                errors.push("snippet contributions need a prefix".to_owned());
            }
            if snippet.body.text().is_empty() {
                errors.push(format!("snippet '{}' has an empty body", snippet.prefix));
            }
        }
        for template in &self.contributes.workspace_templates {
            if template.id.trim().is_empty() || template.label.trim().is_empty() {
                errors.push("workspace templates need id and label".to_owned());
            }
            if template.files.len() > MAX_TEMPLATE_FILES {
                errors.push(format!(
                    "workspace template '{}' has too many files",
                    template.id
                ));
            }
            let mut total = 0usize;
            for (path, content) in &template.files {
                if !safe_relative_path(path) {
                    errors.push(format!(
                        "workspace template '{}' file '{path}' escapes the project",
                        template.id
                    ));
                }
                total = total.saturating_add(content.len());
            }
            for folder in &template.folders {
                if !safe_relative_path(folder) {
                    errors.push(format!(
                        "workspace template '{}' folder '{folder}' escapes the project",
                        template.id
                    ));
                }
            }
            if total > MAX_TEMPLATE_BYTES {
                errors.push(format!(
                    "workspace template '{}' is larger than {} bytes",
                    template.id, MAX_TEMPLATE_BYTES
                ));
            }
        }
        validate_debug_and_task_contributions(self, &mut errors);
        for (index, category) in self.categories.iter().enumerate() {
            if category.trim().is_empty() || category.len() > 64 {
                errors.push(format!("category #{index} must be 1-64 characters"));
            }
            if index >= 6 {
                errors.push("at most 6 categories may be declared".to_owned());
                break;
            }
        }
        for (dependency, minimum) in &self.dependencies {
            if !valid_identifier(dependency) {
                errors.push(format!("invalid dependency id '{dependency}'"));
            } else if dependency.eq_ignore_ascii_case(&self.id()) {
                errors.push("an extension cannot depend on itself".to_owned());
            }
            if !minimum.trim().is_empty() && parse_version(minimum).is_none() {
                errors.push(format!(
                    "dependency '{dependency}' has invalid minimum version '{minimum}'"
                ));
            }
        }
        errors
    }

}

fn validate_debug_and_task_contributions(
    manifest: &ExtensionManifest,
    errors: &mut Vec<String>,
) {
    let mut debug_ids = std::collections::BTreeSet::new();
    for adapter in &manifest.contributes.debug_adapters {
        if !valid_identifier(&adapter.id) {
            errors.push(format!("invalid debug adapter id '{}'", adapter.id));
        } else if !debug_ids.insert(adapter.id.as_str()) {
            errors.push(format!("duplicate debug adapter '{}'", adapter.id));
        }
        if adapter.label.trim().is_empty() {
            errors.push(format!("debug adapter '{}' needs a label", adapter.id));
        }
        if adapter.command.trim().is_empty() {
            errors.push(format!("debug adapter '{}' needs a command", adapter.id));
        }
        if adapter.command.contains(['\n', '\r', '\0'])
            || adapter.args.iter().any(|arg| arg.contains('\0'))
        {
            errors.push(format!(
                "debug adapter '{}' command or arguments contain invalid characters",
                adapter.id
            ));
        }
        for configuration in &adapter.launch_configurations {
            if configuration.name.trim().is_empty() {
                errors.push(format!(
                    "debug adapter '{}' has a launch configuration without a name",
                    adapter.id
                ));
            }
            if !matches!(configuration.request.as_str(), "" | "launch" | "attach") {
                errors.push(format!(
                    "debug adapter '{}' launch configuration '{}' has invalid request '{}'",
                    adapter.id, configuration.name, configuration.request
                ));
            }
            if configuration.program.contains(['\n', '\r', '\0'])
                || configuration.cwd.contains(['\n', '\r', '\0'])
                || configuration.args.iter().any(|arg| arg.contains('\0'))
            {
                errors.push(format!(
                    "debug adapter '{}' launch configuration '{}' contains invalid characters",
                    adapter.id, configuration.name
                ));
            }
        }
    }
    let mut provider_ids = std::collections::BTreeSet::new();
    let mut task_names = std::collections::BTreeSet::new();
    for provider in &manifest.contributes.task_providers {
        if !valid_identifier(&provider.id) {
            errors.push(format!("invalid task provider id '{}'", provider.id));
        } else if !provider_ids.insert(provider.id.as_str()) {
            errors.push(format!("duplicate task provider '{}'", provider.id));
        }
        if provider.label.trim().is_empty() {
            errors.push(format!("task provider '{}' needs a label", provider.id));
        }
        for task in &provider.tasks {
            if task.name.trim().is_empty() || task.command.trim().is_empty() {
                errors.push(format!(
                    "task provider '{}' tasks need name and command",
                    provider.id
                ));
                continue;
            }
            if !task_names.insert(task.name.to_ascii_lowercase()) {
                errors.push(format!("duplicate contributed task '{}'", task.name));
            }
            if task.command.contains(['\n', '\r', '\0'])
                || task.args.iter().any(|arg| arg.contains('\0'))
                || task.cwd.contains(['\n', '\r', '\0'])
            {
                errors.push(format!(
                    "task '{}' command, arguments or cwd contain invalid characters",
                    task.name
                ));
            }
        }
    }
    if (!manifest.contributes.debug_adapters.is_empty()
        || !manifest.contributes.task_providers.is_empty())
        && !manifest.has_capability(Capability::Process)
    {
        errors.push(
            "contributing debug adapters or task providers requires the process capability"
                .to_owned(),
        );
    }
}

fn validate_theme_colors(colors: &ThemeOverrides) -> Option<String> {
    let entries = [
        ("background", &colors.background),
        ("foreground", &colors.foreground),
        ("accent", &colors.accent),
        ("selection", &colors.selection),
        ("gutter", &colors.gutter),
        ("comment", &colors.comment),
        ("keyword", &colors.keyword),
        ("string", &colors.string),
        ("number", &colors.number),
        ("function", &colors.function),
        ("error", &colors.error),
        ("warning", &colors.warning),
    ];
    for (name, value) in entries {
        if let Some(text) = value
            && parse_hex_color(text).is_none()
        {
            return Some(format!("invalid color '{text}' for {name}"));
        }
    }
    None
}

fn type_matches(kind: &str, value: &serde_json::Value) -> bool {
    match kind {
        "" => true,
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => false,
    }
}

fn valid_identifier(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 80
        && trimmed
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        && !trimmed.contains("..")
}

pub fn parse_version(input: &str) -> Option<(u64, u64, u64)> {
    let core = input.trim().split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn version_is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

pub fn is_javascript_entry_point(input: &str) -> bool {
    let trimmed = input.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.ends_with(".js") || lower.ends_with(".cjs") || lower.ends_with(".mjs") {
        return true;
    }
    let file_name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    !file_name.is_empty() && !file_name.contains('.')
}

pub fn safe_relative_path(input: &str) -> bool {
    let trimmed = input.trim();
    if trimmed.is_empty()
        || trimmed.len() > 240
        || trimmed.contains('\0')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
    {
        return false;
    }
    let normalized = trimmed.replace('\\', "/");
    if normalized.contains(':') || normalized.starts_with("//") {
        return false;
    }
    let path = Path::new(&normalized);
    if path.is_absolute() {
        return false;
    }
    let mut depth = 0i32;
    for component in path.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    depth >= 0 && normalized != ".."
}

pub fn resolve_package_path(root: &Path, relative: &str) -> Option<PathBuf> {
    if !safe_relative_path(relative) {
        return None;
    }
    let root_canonical = fs::canonicalize(root).ok()?;
    let candidate = root_canonical.join(relative.replace('\\', "/"));
    let canonical = fs::canonicalize(&candidate).ok()?;
    if !canonical.starts_with(&root_canonical) {
        return None;
    }
    if !canonical.is_file() {
        return None;
    }
    Some(canonical)
}

pub fn resolve_extension_entry_point(root: &Path, relative: &str) -> Option<PathBuf> {
    if let Some(path) = resolve_package_path(root, relative) {
        return Some(path);
    }
    if !is_javascript_entry_point(relative) {
        return None;
    }
    let normalized = relative.trim().replace('\\', "/");
    let file_name = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    if file_name.contains('.') {
        return None;
    }
    for suffix in ["js", "cjs", "mjs"] {
        if let Some(path) = resolve_package_path(root, &format!("{normalized}.{suffix}")) {
            return Some(path);
        }
    }
    None
}

pub fn load_manifest_from_dir(dir: &Path) -> Result<LoadedManifest, String> {
    let nova_path = dir.join("extension.json");
    if nova_path.is_file() {
        let bytes = fs::read(&nova_path)
            .map_err(|error| format!("Could not read extension.json: {error}"))?;
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err("extension.json is too large".to_owned());
        }
        let mut manifest: ExtensionManifest = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid extension.json: {error}"))?;
        manifest.migrate();
        let errors = manifest.validate();
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        if let Some(main) = manifest.main.as_deref()
            && if is_javascript_entry_point(main) {
                resolve_extension_entry_point(dir, main).is_none()
            } else {
                resolve_package_path(dir, main).is_none()
            }
        {
            return Err(format!("Extension entry point '{main}' was not found"));
        }
        for grammar in &manifest.contributes.grammars {
            if resolve_package_path(dir, &grammar.path).is_none() {
                return Err(format!("Grammar file '{}' was not found", grammar.path));
            }
        }
        return Ok(LoadedManifest {
            manifest,
            warnings: Vec::new(),
        });
    }
    Err("No extension.json found in the extension folder".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> ExtensionManifest {
        ExtensionManifest {
            name: "sample".into(),
            publisher: "acme".into(),
            version: "1.2.3".into(),
            capabilities: vec![Capability::Ui],
            ..Default::default()
        }
    }

    #[test]
    fn safe_relative_paths_block_traversal_and_absolute_paths() {
        assert!(safe_relative_path("src/main.rs"));
        assert!(safe_relative_path("assets/./icon.svg"));
        assert!(!safe_relative_path("../secret.txt"));
        assert!(!safe_relative_path("src/../../secret.txt"));
        assert!(!safe_relative_path("C:/Windows/System32/cmd.exe"));
        assert!(!safe_relative_path("/etc/passwd"));
        assert!(!safe_relative_path("\\\\server\\share\\file"));
        assert!(!safe_relative_path("a\0b"));
    }

    #[test]
    fn manifest_validation_catches_contract_violations() {
        let valid = base();
        assert!(valid.validate().is_empty(), "{:?}", valid.validate());
        let mut bad = base();
        bad.name = "Bad Name".into();
        bad.version = "latest".into();
        bad.api_version = 99;
        bad.main = Some("../escape.wat".into());
        bad.contributes.commands.push(CommandContribution {
            command: "".into(),
            title: "".into(),
            ..Default::default()
        });
        assert!(bad.validate().len() >= 4);
    }

    #[test]
    fn capability_contract_requires_explicit_write_read_network_and_process() {
        let mut manifest = base();
        manifest.capabilities = vec![Capability::WorkspaceWrite];
        assert!(manifest.validate().iter().any(|e| e.contains("workspaceRead")));
        manifest.capabilities = vec![Capability::Network];
        assert!(manifest.validate().iter().any(|e| e.contains("networkAllowlist")));
        manifest.capabilities = vec![Capability::Ui];
        manifest.contributes.lsp.push(LspContribution {
            language: "foo".into(),
            command: "foo-lsp".into(),
            ..Default::default()
        });
        assert!(manifest.validate().iter().any(|e| e.contains("process")));
    }

    #[test]
    fn workspace_untrusted_activation_strips_privileged_capabilities() {
        let mut manifest = base();
        manifest.capabilities = vec![
            Capability::Ui,
            Capability::WorkspaceRead,
            Capability::Network,
        ];
        assert!(!manifest.activation_allowed(false));
        assert_eq!(manifest.effective_capabilities(false), vec![Capability::Ui]);
        assert!(manifest.activation_allowed(true));
        manifest.capabilities = vec![Capability::Ui];
        assert!(manifest.activation_allowed(false));
    }

    #[test]
    fn camel_case_native_manifest_contract_roundtrips() {
        let json = r##"{
            "name": "camel",
            "publisher": "acme",
            "displayName": "Camel Display",
            "version": "1.0.0",
            "apiVersion": 2,
            "main": "guest.wat",
            "capabilities": ["ui"],
            "categories": ["Programming Languages", "Formatters"],
            "dependencies": { "acme.base": "1.2.0", "acme.optional": "" },
            "networkAllowlist": [],
            "activationEvents": ["onCommand:acme.hello", "onLanguage:sample"],
            "contributes": {
                "commands": [{ "command": "acme.hello", "title": "Hello" }],
                "keybindings": [{ "command": "acme.hello", "key": "ctrl+alt+h", "when": "editorTextFocus && resourceExtname == .sample" }],
                "menus": [{ "command": "acme.hello", "menu": "editor/context", "group": "navigation", "when": "resourceLanguage == sample && workspaceTrusted" }],
                "debugAdapters": [{
                    "id": "sample-dap",
                    "label": "Sample DAP",
                    "languages": ["sample"],
                    "command": "sample-dap",
                    "args": ["--stdio"],
                    "installHint": "Install sample-dap",
                    "launchConfigurations": [{ "name": "Sample: launch", "request": "launch", "program": "${workspaceFolder}/main.sample", "args": ["--debug"] }]
                }],
                "taskProviders": [{
                    "id": "sample-tasks",
                    "label": "Sample tasks",
                    "languages": ["sample"],
                    "tasks": [{ "name": "Sample: build", "command": "samplec", "args": ["build"], "group": "build", "problemMatcher": "$sample" }]
                }],
                "statusBar": [{ "id": "camel", "text": "Camel", "alignment": "right" }],
                "configuration": {
                    "title": "Camel",
                    "properties": { "greeting": { "type": "string", "default": "hi" } }
                },
                "languages": [{
                    "id": "sample",
                    "extensions": [".sample"],
                    "lineComment": "#",
                    "blockComment": { "start": "/*", "end": "*/" },
                    "tabSize": 2,
                    "indentSize": 4,
                    "formatter": "extension"
                }],
                "lsp": [{
                    "language": "sample",
                    "command": "sample-lsp",
                    "fileExtensions": ["sample"],
                    "installHint": "install sample-lsp"
                }],
                "iconThemes": [{
                    "id": "camel-icons",
                    "label": "Camel Icons",
                    "mappings": { "sample": "SMP" }
                }],
                "workspaceTemplates": [{
                    "id": "camel-template",
                    "label": "Camel Template",
                    "files": { "README.md": "hello" },
                    "folders": ["src"]
                }]
            }
        }"##;
        let mut manifest: ExtensionManifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.display_name, "Camel Display");
        assert_eq!(manifest.api_version, EXTENSION_API_VERSION);
        assert_eq!(
            manifest.activation_events,
            vec!["onCommand:acme.hello", "onLanguage:sample"]
        );
        assert_eq!(
            manifest.categories,
            vec!["Programming Languages".to_string(), "Formatters".to_string()]
        );
        assert_eq!(manifest.dependencies.get("acme.base").map(String::as_str), Some("1.2.0"));
        assert_eq!(manifest.contributes.keybindings[0].when, "editorTextFocus && resourceExtname == .sample");
        assert_eq!(manifest.contributes.menus[0].when, "resourceLanguage == sample && workspaceTrusted");
        assert_eq!(manifest.contributes.status_bar[0].id, "camel");
        assert_eq!(manifest.contributes.status_bar[0].alignment, StatusAlignment::Right);
        assert_eq!(manifest.contributes.configuration.title, "Camel");
        let language = &manifest.contributes.languages[0];
        assert_eq!(language.line_comment.as_deref(), Some("#"));
        assert_eq!(language.tab_size, Some(2));
        assert_eq!(language.indent_size, Some(4));
        assert_eq!(manifest.contributes.lsp[0].file_extensions, vec!["sample"]);
        assert_eq!(manifest.contributes.lsp[0].install_hint, "install sample-lsp");
        assert_eq!(
            manifest.contributes.icon_themes[0].mappings.get("sample").map(String::as_str),
            Some("SMP")
        );
        assert_eq!(manifest.contributes.workspace_templates[0].id, "camel-template");
        let adapter = &manifest.contributes.debug_adapters[0];
        assert_eq!(adapter.id, "sample-dap");
        assert_eq!(adapter.args, vec!["--stdio"]);
        assert_eq!(adapter.launch_configurations[0].program, "${workspaceFolder}/main.sample");
        let task = &manifest.contributes.task_providers[0].tasks[0];
        assert_eq!(task.name, "Sample: build");
        assert_eq!(task.command, "samplec");
        // Process-backed contributions require `process`; adding it makes the contract valid.
        let errors = manifest.validate();
        assert!(errors.iter().any(|error| error.contains("process")), "{errors:?}");
        manifest.capabilities.push(Capability::Process);
        assert!(manifest.validate().is_empty(), "{:?}", manifest.validate());

        // Explicit unknown API versions are rejected by manifest loading.
        let dir = std::env::temp_dir().join(format!("nova-manifest-api-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("extension.json"),
            r#"{"name":"old","publisher":"acme","version":"1.0.0","apiVersion":3}"#,
        )
        .unwrap();
        let error = load_manifest_from_dir(&dir).unwrap_err();
        assert!(error.contains("unsupported extension apiVersion 3"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn api_v1_fixtures_remain_compatible_and_v2_contract_violations_are_reported() {
        let v1: ExtensionManifest = serde_json::from_str(
            r#"{
                "name": "v1-ext",
                "publisher": "acme",
                "version": "0.9.0",
                "apiVersion": 1,
                "capabilities": ["ui"],
                "contributes": {
                    "commands": [{ "command": "v1.hello", "title": "Hello" }],
                    "keybindings": [{ "command": "v1.hello", "key": "ctrl+alt+1", "when": "editorTextFocus" }]
                }
            }"#,
        )
        .unwrap();
        assert_eq!(v1.api_version, 1);
        assert!(v1.validate().is_empty(), "{:?}", v1.validate());

        let mut bad = base();
        bad.api_version = 2;
        bad.capabilities = vec![Capability::Ui, Capability::Process];
        bad.dependencies.insert("acme.missing".into(), "not-a-version".into());
        bad.contributes.keybindings.push(KeybindingContribution {
            command: "acme.hello".into(),
            key: "ctrl+alt+h".into(),
            when: "editorTextFocus &&".into(),
        });
        bad.contributes.debug_adapters.push(DebugAdapterContribution {
            id: "bad adapter".into(),
            label: String::new(),
            command: "x
y".into(),
            ..Default::default()
        });
        bad.contributes.task_providers.push(TaskProviderContribution {
            id: "tasks".into(),
            label: "Tasks".into(),
            languages: vec!["sample".into()],
            tasks: vec![TaskDefinitionContribution {
                name: "Dup".into(),
                command: "a".into(),
                ..Default::default()
            }],
        });
        bad.contributes.task_providers.push(TaskProviderContribution {
            id: "tasks".into(),
            label: "Tasks".into(),
            languages: vec!["sample".into()],
            tasks: vec![TaskDefinitionContribution {
                name: "dup".into(),
                command: "b".into(),
                ..Default::default()
            }],
        });
        let errors = bad.validate();
        assert!(errors.iter().any(|error| error.contains("invalid minimum version")), "{errors:?}");
        assert!(errors.iter().any(|error| error.contains("invalid when clause")), "{errors:?}");
        assert!(errors.iter().any(|error| error.contains("invalid debug adapter id")), "{errors:?}");
        assert!(errors.iter().any(|error| error.contains("duplicate task provider")), "{errors:?}");
        assert!(errors.iter().any(|error| error.contains("duplicate contributed task")), "{errors:?}");

        let mut no_process = base();
        no_process.contributes.task_providers.push(TaskProviderContribution {
            id: "tasks".into(),
            label: "Tasks".into(),
            languages: vec!["sample".into()],
            tasks: vec![TaskDefinitionContribution {
                name: "Task".into(),
                command: "run".into(),
                ..Default::default()
            }],
        });
        assert!(no_process.validate().iter().any(|error| error.contains("process capability")), "{:?}", no_process.validate());
    }

    #[test]
    fn legacy_manifests_migrate_to_api_v1_and_canonical_camel_case() {
        let legacy: ExtensionManifest = serde_json::from_str(
            r#"{
                "name": "legacy",
                "display_name": "Legacy Display",
                "publisher": "acme",
                "version": "0.1.0",
                "api_version": 0,
                "network_allowlist": [],
                "activation_events": ["onLanguage:sample"],
                "capabilities": ["ui"],
                "contributes": {
                    "status_bar": [{"id": "legacy", "text": "Legacy"}],
                    "icon_themes": [{"id": "icons", "mappings": {"rs": "RS"}}],
                    "workspace_templates": [{"id": "t", "label": "T"}]
                }
            }"#,
        )
        .expect("legacy manifest deserializes");
        assert_eq!(legacy.api_version, 0);
        assert!(legacy.validate().iter().any(|error| error.contains("apiVersion 0")));
        let mut migrated = legacy;
        assert!(migrated.migrate());
        assert_eq!(migrated.api_version, EXTENSION_API_VERSION);
        assert!(!migrated.migrate());
        assert!(migrated.validate().is_empty(), "{:?}", migrated.validate());
        let canonical = serde_json::to_value(&migrated).unwrap();
        assert_eq!(canonical["apiVersion"], EXTENSION_API_VERSION);
        assert!(canonical.get("api_version").is_none());
        assert!(canonical["contributes"].get("iconThemes").is_some());
        assert!(canonical["contributes"].get("icon_themes").is_none());

        let dir = std::env::temp_dir().join(format!("nova-manifest-legacy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("extension.json"),
            r#"{
                "name": "legacy-load",
                "publisher": "acme",
                "version": "0.1.0",
                "apiVersion": 0,
                "capabilities": ["ui"],
                "contributes": { "statusBar": [{"id": "s", "text": "S"}] }
            }"#,
        )
        .unwrap();
        let loaded = load_manifest_from_dir(&dir).expect("legacy manifest loads");
        assert_eq!(loaded.manifest.api_version, EXTENSION_API_VERSION);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(parse_version("1.2.3"), Some((1, 2, 3)));
        assert!(version_is_newer("1.10.0", "1.9.9"));
        assert!(!version_is_newer("1.0.0", "1.0.0"));
        assert!(!version_is_newer("bad", "1.0.0"));
    }
}
