pub mod catalog;
pub mod context;
pub mod dev;
pub mod external;
pub mod grammar;
pub mod icons;
pub mod js_bridge;
pub mod js_controllers;
pub mod js_host;
pub mod js_support;
pub mod manifest;
pub mod marketplace;
pub mod registry;
pub mod sandbox;
pub mod signature;
pub mod webview;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use manifest::{
    Capability, DebugAdapterContribution, ExtensionManifest, FormatterContribution,
    LinterContribution, TaskProviderContribution, ThemeContribution,
    WorkspaceTemplateContribution, parse_version, safe_relative_path, version_is_newer,
};
use registry::{ExtensionRegistry, InstalledExtension, MarketplaceScan, PackageReview};
use sandbox::{InvocationResult, SandboxError, SandboxLimits, SandboxRequest};

pub use dev::run_cli;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LintDiagnostic {
    #[serde(default = "default_line")]
    pub line: usize,
    #[serde(default = "default_column")]
    pub column: usize,
    #[serde(default = "default_severity")]
    pub severity: String,
    #[serde(default)]
    pub message: String,
}

fn default_line() -> usize {
    1
}
fn default_column() -> usize {
    1
}
fn default_severity() -> String {
    "warning".to_string()
}

pub struct ExtensionManager {
    registry: ExtensionRegistry,
    marketplace_sources: Vec<PathBuf>,
    allow_unsigned: bool,
    last_hot_reload_poll: std::time::Instant,
    js_hosts: std::collections::BTreeMap<String, js_host::JsExtensionHost>,
    js_notifications: Vec<js_host::JsNotification>,
    js_command_results: Vec<(String, String, Result<String, String>)>,
    js_status_items: std::collections::BTreeMap<String, std::collections::BTreeMap<String, js_host::DynamicStatusItem>>,
    pub(crate) js_bridge: js_bridge::JsBridgeState,
    pub revision: u64,
    pub last_error: Option<String>,
    pub status_message: Option<String>,
}

fn bundled_package_fingerprint(files: &[(&str, &[u8])]) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for (relative, bytes) in files {
        for byte in relative.as_bytes().iter().chain(bytes.iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn seed_bundled_extensions(root: &Path) {
    let installed_root = root.join("installed");
    for (package, files) in BUNDLED_EXTENSIONS {
        let destination = installed_root.join(package);
        let marker_name = format!(".bundled-{}", bundled_package_fingerprint(files));
        let marker = destination.join(&marker_name);
        if marker.is_file() {
            continue;
        }
        for (relative, bytes) in *files {
            if !manifest::safe_relative_path(relative) {
                continue;
            }
            let target = destination.join(relative);
            if let Some(parent) = target.parent()
                && std::fs::create_dir_all(parent).is_err()
            {
                continue;
            }
            let _ = std::fs::write(target, bytes);
        }
        if let Ok(entries) = std::fs::read_dir(&destination) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(".bundled-") && name.as_ref() != marker_name {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let _ = std::fs::write(&marker, "bundled");
    }
}

include!(concat!(env!("OUT_DIR"), "/bundled_extensions.rs"));

impl ExtensionManager {
    pub fn new_with_bundled(root: PathBuf) -> Self {
        seed_bundled_extensions(&root);
        Self::new(root)
    }

    pub fn new(root: PathBuf) -> Self {
        let mut marketplace_sources = Vec::new();
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/extensions");
        if bundled.is_dir() {
            marketplace_sources.push(bundled);
        }
        Self {
            registry: ExtensionRegistry::new(root),
            marketplace_sources,
            allow_unsigned: false,
            last_hot_reload_poll: std::time::Instant::now(),
            js_hosts: std::collections::BTreeMap::new(),
            js_notifications: Vec::new(),
            js_command_results: Vec::new(),
            js_status_items: std::collections::BTreeMap::new(),
            js_bridge: js_bridge::JsBridgeState::default(),
            revision: 0,
            last_error: None,
            status_message: None,
        }
    }

    pub fn registry(&self) -> &ExtensionRegistry {
        &self.registry
    }

    pub fn reload(&mut self) {
        self.shutdown_all_js_hosts();
        self.registry.refresh();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn allow_unsigned(&self) -> bool {
        self.allow_unsigned
    }

    pub fn set_allow_unsigned(&mut self, allow: bool) {
        self.allow_unsigned = allow;
    }

    pub fn extra_marketplace_sources(&self) -> &[PathBuf] {
        &self.marketplace_sources
    }

    pub fn add_marketplace_source(&mut self, path: PathBuf) {
        if !self.marketplace_sources.contains(&path) {
            self.marketplace_sources.push(path);
        }
    }

    pub fn scan_marketplace(&self) -> MarketplaceScan {
        self.registry.scan_marketplace(&self.marketplace_sources)
    }

    pub fn active_extensions(&self, workspace_trusted: bool) -> Vec<&InstalledExtension> {
        let installed = self.registry.installed().collect::<Vec<_>>();
        installed
            .iter()
            .copied()
            .filter(|ext| ext.active(workspace_trusted))
            .filter(|ext| {
                ext.manifest.dependencies.iter().all(|(dependency, minimum)| {
                    installed.iter().any(|candidate| {
                        candidate.enabled
                            && dependency_satisfied(&candidate.manifest, dependency, minimum)
                    })
                })
            })
            .collect()
    }

    /// Returns `(dependency id, minimum version, satisfied, detail)` rows for
    /// the capability review and installed-extension cards.
    pub fn dependency_status(
        &self,
        manifest: &ExtensionManifest,
    ) -> Vec<(String, String, bool, String)> {
        manifest
            .dependencies
            .iter()
            .map(|(dependency, minimum)| {
                match self
                    .registry
                    .installed()
                    .find(|ext| ext.manifest.id().eq_ignore_ascii_case(dependency))
                {
                    Some(ext) if !ext.enabled => (
                        dependency.clone(),
                        minimum.clone(),
                        false,
                        format!("{} v{} is installed but disabled", dependency, ext.version()),
                    ),
                    Some(ext)
                        if minimum.trim().is_empty()
                            || version_is_newer(ext.version(), minimum)
                            || parse_version(ext.version()) == parse_version(minimum) =>
                    {
                        (
                            dependency.clone(),
                            minimum.clone(),
                            true,
                            format!("{} v{} installed", dependency, ext.version()),
                        )
                    }
                    Some(ext) => (
                        dependency.clone(),
                        minimum.clone(),
                        false,
                        format!(
                            "{} v{} installed, requires >= {}",
                            dependency,
                            ext.version(),
                            minimum
                        ),
                    ),
                    None => (
                        dependency.clone(),
                        minimum.clone(),
                        false,
                        format!("{dependency} is not installed"),
                    ),
                }
            })
            .collect()
    }

    pub fn debug_adapters(&self, workspace_trusted: bool) -> Vec<(String, DebugAdapterContribution)> {
        self.active_extensions(workspace_trusted)
            .into_iter()
            .flat_map(|extension| {
                extension
                    .manifest
                    .contributes
                    .debug_adapters
                    .iter()
                    .cloned()
                    .map(move |adapter| (extension.id(), adapter))
            })
            .collect()
    }

    pub fn task_providers(&self, workspace_trusted: bool) -> Vec<(String, TaskProviderContribution)> {
        self.active_extensions(workspace_trusted)
            .into_iter()
            .flat_map(|extension| {
                extension
                    .manifest
                    .contributes
                    .task_providers
                    .iter()
                    .cloned()
                    .map(move |provider| (extension.id(), provider))
            })
            .collect()
    }

    pub fn enabled_manifests(&self) -> Vec<&ExtensionManifest> {
        self.registry
            .installed()
            .filter(|extension| extension.enabled)
            .map(|extension| &extension.manifest)
            .collect()
    }

    /// Grammars are declarative metadata and stay available in untrusted
    /// workspaces; launching language servers or extension code remains gated.
    pub fn loaded_grammars(&self, _workspace_trusted: bool) -> Vec<ContributedGrammar> {
        let enabled = self
            .registry
            .installed()
            .filter(|extension| extension.enabled)
            .collect::<Vec<_>>();
        let languages: Vec<manifest::LanguageContribution> = enabled
            .iter()
            .flat_map(|extension| extension.manifest.contributes.languages.iter().cloned())
            .collect();
        let mut grammars = Vec::new();
        for extension in enabled {
            for contribution in &extension.manifest.contributes.grammars {
                let language_id = contribution.language.trim();
                if language_id.is_empty() || contribution.path.trim().is_empty() {
                    continue;
                }
                let Some(path) =
                    manifest::resolve_package_path(&extension.path, &contribution.path)
                else {
                    continue;
                };
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                if !metadata.is_file() || metadata.len() > 1024 * 1024 {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(mut parsed) = grammar::parse_textmate(&text) else {
                    continue;
                };
                if parsed.language.trim().is_empty() {
                    parsed.language = language_id.to_owned();
                }
                let language = languages
                    .iter()
                    .find(|language| language.id.eq_ignore_ascii_case(language_id));
                let mut extensions: Vec<String> = language
                    .map(|language| {
                        language
                            .extensions
                            .iter()
                            .map(|extension| {
                                extension.trim_start_matches('.').to_ascii_lowercase()
                            })
                            .filter(|extension| !extension.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                let filenames = language
                    .map(|language| language.filenames.clone())
                    .unwrap_or_default();
                if extensions.is_empty() && filenames.is_empty() {
                    extensions.push(language_id.trim_start_matches('.').to_ascii_lowercase());
                }
                let mut fingerprint_input = String::new();
                fingerprint_input.push_str(&extension.id());
                fingerprint_input.push('\0');
                fingerprint_input.push_str(language_id);
                fingerprint_input.push('\0');
                fingerprint_input.push_str(&text);
                let fingerprint = fnv1a_hex(fingerprint_input.as_bytes());
                grammars.push(ContributedGrammar {
                    language: language_id.to_ascii_lowercase(),
                    extensions,
                    filenames,
                    fingerprint,
                    grammar: parsed,
                });
            }
        }
        grammars
    }

    pub fn review(&self, path: &Path) -> Result<PackageReview, String> {
        self.registry.review_package(path)
    }

    pub fn install(
        &mut self,
        source: &Path,
        allow_unsigned: bool,
        trust_signer: bool,
    ) -> Result<String, String> {
        self.shutdown_all_js_hosts();
        let result = self.registry.install(source, allow_unsigned, trust_signer);
        match &result {
            Ok(message) => {
                self.status_message = Some(message.clone());
                self.last_error = None;
                self.revision = self.revision.wrapping_add(1);
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.registry.append_log("install", &[format!("Install failed: {err}")]);
            }
        }
        result
    }

    pub fn uninstall(&mut self, id: &str) -> Result<(), String> {
        self.shutdown_js_host(id);
        let result = self.registry.uninstall(id);
        if result.is_ok() {
            self.revision = self.revision.wrapping_add(1);
            self.status_message = Some(format!("Uninstalled {id}"));
        }
        result
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        if !enabled {
            self.shutdown_js_host(id);
        }
        let result = self.registry.set_enabled(id, enabled);
        if result.is_ok() {
            self.revision = self.revision.wrapping_add(1);
        }
        result
    }

    pub fn link_dev(&mut self, path: &Path) -> Result<String, String> {
        self.shutdown_all_js_hosts();
        let result = self.registry.link_dev(path);
        if result.is_ok() {
            self.revision = self.revision.wrapping_add(1);
        }
        result
    }

    pub fn unlink_dev(&mut self, id: &str) -> Result<(), String> {
        self.shutdown_js_host(id);
        let result = self.registry.unlink_dev(id);
        if result.is_ok() {
            self.revision = self.revision.wrapping_add(1);
        }
        result
    }

    pub fn poll_dev_reload(&mut self) -> Vec<String> {
        if self.last_hot_reload_poll.elapsed() < std::time::Duration::from_millis(750) {
            return Vec::new();
        }
        self.last_hot_reload_poll = std::time::Instant::now();
        let changed = self.registry.dev_reload_if_changed();
        if !changed.is_empty() {
            for id in &changed {
                self.shutdown_js_host(id);
            }
            self.revision = self.revision.wrapping_add(1);
            self.status_message = Some(format!("Hot reloaded: {}", changed.join(", ")));
        }
        changed
    }

    fn invoke_extension(
        &mut self,
        extension: &InstalledExtension,
        export: &str,
        input: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
    ) -> Result<InvocationResult, String> {
        if !extension.enabled {
            return Err(format!("extension `{}` is disabled", extension.id()));
        }
        if !extension.manifest.activation_allowed(workspace_trusted) {
            return Err(format!(
                "extension `{}` requires workspace trust for its capabilities: {}",
                extension.id(),
                extension
                    .manifest
                    .capabilities
                    .iter()
                    .map(|cap| cap.label())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let Some(main) = extension.manifest.main.as_deref() else {
            return Err(format!(
                "extension `{}` has no executable entry point (declarative-only package)",
                extension.id()
            ));
        };
        if manifest::is_javascript_entry_point(main) {
            return Err(format!(
                "extension `{}` uses a JavaScript entry point; only command execution is supported by the JavaScript host so far",
                extension.id()
            ));
        }
        let Some(wasm_path) = manifest::resolve_package_path(&extension.path, main) else {
            return Err(format!(
                "extension `{}` entry point `{main}` is missing or escapes the package",
                extension.id()
            ));
        };
        let wasm = std::fs::read(&wasm_path)
            .map_err(|err| format!("read extension module {}: {err}", wasm_path.display()))?;
        let capabilities = extension
            .manifest
            .effective_capabilities(workspace_trusted);
        let root = if workspace_trusted {
            workspace_root.map(Path::to_path_buf)
        } else {
            None
        };
        let request = SandboxRequest {
            wasm: &wasm,
            export,
            input,
            capabilities,
            workspace_root: root,
            network_allowlist: extension.manifest.network_allowlist.clone(),
            limits: SandboxLimits::default(),
        };
        match sandbox::invoke(&request) {
            Ok(result) => {
                let mut log_lines = Vec::new();
                for line in &result.logs {
                    log_lines.push(format!("[{export}] {line}"));
                }
                if result.logs_truncated {
                    log_lines.push(format!("[{export}] WARN extension log output truncated"));
                }
                if !log_lines.is_empty() {
                    self.registry.append_log(&extension.id(), &log_lines);
                }
                Ok(result)
            }
            Err(err) => {
                let message = match &err {
                    SandboxError::Compile(msg) => format!("compile error: {msg}"),
                    SandboxError::Instantiate(msg) => format!("startup error: {msg}"),
                    SandboxError::MissingExport(name) => format!("missing export `{name}`"),
                    SandboxError::Trap(msg) => format!("crashed (isolated): {msg}"),
                    SandboxError::InvalidOutput(msg) => format!("invalid output: {msg}"),
                };
                self.registry.append_log(
                    &extension.id(),
                    &[format!("[{export}] ERROR {message}")],
                );
                Err(format!("extension `{}` {message}", extension.id()))
            }
        }
    }

    pub fn run_command(
        &mut self,
        extension_id: &str,
        command: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
    ) -> Result<String, String> {
        let Some(extension) = self.registry.get(extension_id).cloned() else {
            return Err(format!("extension `{extension_id}` is not installed"));
        };
        if extension
            .manifest
            .main
            .as_deref()
            .is_some_and(manifest::is_javascript_entry_point)
        {
            return self.run_js_command(&extension, command, workspace_root, workspace_trusted);
        }
        let envelope = serde_json::json!({
            "apiVersion": manifest::EXTENSION_API_VERSION,
            "extension": extension_id,
            "command": command,
            "workspace": workspace_root.map(|p| p.display().to_string()),
            "args": [],
            "settings": self.registry.configuration_values(extension_id),
        });
        let input = serde_json::to_string(&envelope).unwrap_or_else(|_| "{}".to_string());
        let result = self.invoke_extension(
            &extension,
            "nova_run",
            &input,
            workspace_root,
            workspace_trusted,
        )?;
        Ok(result.output)
    }

    pub fn format_document(
        &mut self,
        language: &str,
        source: &str,
        file_path: Option<&Path>,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        only_extension: Option<&str>,
    ) -> Result<Option<(String, String)>, String> {
        let active: Vec<InstalledExtension> = self
            .active_extensions(workspace_trusted)
            .into_iter()
            .cloned()
            .collect();
        let candidates: Vec<(InstalledExtension, FormatterContribution)> = active
            .iter()
            .filter(|ext| only_extension.map(|id| id == ext.id()).unwrap_or(true))
            .flat_map(|ext| {
                ext.manifest
                    .contributes
                    .formatters
                    .iter()
                    .filter(|formatter| formatter.language.eq_ignore_ascii_case(language))
                    .map(move |formatter| (ext.clone(), formatter.clone()))
            })
            .collect();
        if let Some((extension, formatter)) = candidates.into_iter().next() {
            let result = self.invoke_extension(
                &extension,
                &formatter.export,
                source,
                workspace_root,
                workspace_trusted,
            )?;
            return Ok(Some((extension.id(), result.output)));
        }
        let external_candidate = active
            .iter()
            .filter(|ext| only_extension.map(|id| id == ext.id()).unwrap_or(true))
            .filter(|ext| ext.manifest.has_capability(Capability::Process))
            .flat_map(|ext| {
                ext.manifest
                    .contributes
                    .external_formatters
                    .iter()
                    .filter(|formatter| formatter.language.eq_ignore_ascii_case(language))
                    .map(move |formatter| (ext.clone(), formatter.clone()))
            })
            .next();
        let Some((extension, formatter)) = external_candidate else {
            return Ok(None);
        };
        let result = external::format_document(
            &extension.id(),
            &extension.path,
            &formatter,
            language,
            source,
            file_path,
            workspace_root,
        );
        if let Err(error) = &result {
            self.registry
                .append_log(&extension.id(), &[format!("[external format] ERROR {error}")]);
        }
        result.map(|output| Some((extension.id(), output)))
    }

    pub fn lint_document(
        &mut self,
        language: &str,
        source: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
    ) -> (Vec<LintDiagnostic>, Vec<String>) {
        let candidates: Vec<(InstalledExtension, LinterContribution)> = self
            .active_extensions(workspace_trusted)
            .into_iter()
            .flat_map(|ext| {
                ext.manifest
                    .contributes
                    .linters
                    .iter()
                    .filter(|linter| linter.language.eq_ignore_ascii_case(language))
                    .map(move |linter| (ext.clone(), linter.clone()))
            })
            .collect();
        let mut diagnostics = Vec::new();
        let mut errors = Vec::new();
        for (extension, linter) in candidates {
            match self.invoke_extension(
                &extension,
                &linter.export,
                source,
                workspace_root,
                workspace_trusted,
            ) {
                Ok(result) => match parse_lint_output(&result.output) {
                    Ok(mut parsed) => diagnostics.append(&mut parsed),
                    Err(err) => errors.push(format!("{}: {err}", extension.id())),
                },
                Err(err) => errors.push(err),
            }
        }
        (diagnostics, errors)
    }

    pub fn formatter_for_language(
        &self,
        language: &str,
        workspace_trusted: bool,
    ) -> Option<(String, String)> {
        for ext in self.active_extensions(workspace_trusted) {
            for formatter in &ext.manifest.contributes.formatters {
                if formatter.language.eq_ignore_ascii_case(language) {
                    return Some((ext.id(), formatter.export.clone()));
                }
            }
            if ext.manifest.has_capability(Capability::Process)
                && ext
                    .manifest
                    .contributes
                    .external_formatters
                    .iter()
                    .any(|formatter| formatter.language.eq_ignore_ascii_case(language))
            {
                return Some((ext.id(), "external".to_owned()));
            }
        }
        None
    }

    pub fn dev_links(&self) -> Vec<(String, PathBuf)> {
        self.registry.dev_links()
    }

    pub fn configuration_values(
        &self,
        extension_id: &str,
    ) -> std::collections::BTreeMap<String, serde_json::Value> {
        self.registry.configuration_values(extension_id)
    }

    pub fn set_configuration_value(
        &mut self,
        extension_id: &str,
        key: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        let result = self.registry.set_configuration_value(extension_id, key, value);
        if result.is_ok() {
            self.revision = self.revision.wrapping_add(1);
            self.status_message = Some(format!("Updated {extension_id} setting {key}"));
        } else if let Err(err) = &result {
            self.last_error = Some(err.clone());
        }
        result
    }

    pub fn reset_configuration(&mut self, extension_id: &str) -> Result<(), String> {
        let result = self.registry.reset_configuration(extension_id);
        if result.is_ok() {
            self.revision = self.revision.wrapping_add(1);
        }
        result
    }

    pub fn clear_logs(&mut self) {
        self.registry.clear_logs();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn icon_mappings(&self, theme_id: &str, workspace_trusted: bool) -> Vec<(String, String)> {
        let manifests = self.registry.active_manifests(workspace_trusted);
        icon_theme_mappings(&manifests, theme_id)
            .into_iter()
            .map(|(pattern, badge)| (pattern.to_string(), badge.to_string()))
            .collect()
    }

    pub fn icon_theme_source(
        &self,
        theme_id: &str,
        workspace_trusted: bool,
    ) -> Option<icons::IconThemeSource> {
        let theme_id = theme_id.trim();
        if theme_id.is_empty() {
            return None;
        }
        let extensions = self.active_extensions(workspace_trusted);
        for qualified in [true, false] {
            for extension in &extensions {
                let manifest = &extension.manifest;
                for theme in &manifest.contributes.icon_themes {
                    let matches = if qualified {
                        format!("{}:{}", manifest.id(), theme.id) == theme_id
                    } else {
                        theme.id == theme_id
                    };
                    if matches {
                        return Some(icons::IconThemeSource {
                            extension_id: manifest.id(),
                            theme_id: theme.id.clone(),
                            label: if theme.label.trim().is_empty() {
                                theme.id.clone()
                            } else {
                                theme.label.clone()
                            },
                            package_root: extension.path.clone(),
                            theme_path: theme.path.clone(),
                            mappings: theme.mappings.clone(),
                        });
                    }
                }
            }
        }
        None
    }
}

pub fn parse_lint_output(text: &str) -> Result<Vec<LintDiagnostic>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|e| format!("linter output is not JSON: {e}"))?;
    let array = value
        .as_array()
        .ok_or_else(|| "linter output must be a JSON array".to_string())?;
    let mut diagnostics = Vec::new();
    for item in array.iter().take(500) {
        let line = item
            .get("line")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;
        let column = item
            .get("column")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;
        let severity = match item.get("severity") {
            Some(serde_json::Value::String(text)) => text.to_ascii_lowercase(),
            Some(serde_json::Value::Number(number)) => match number.as_u64() {
                Some(1) => "error".to_string(),
                Some(2) => "warning".to_string(),
                Some(3) => "info".to_string(),
                Some(4) => "hint".to_string(),
                _ => "warning".to_string(),
            },
            _ => "warning".to_string(),
        };
        let message = item
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if message.is_empty() {
            continue;
        }
        diagnostics.push(LintDiagnostic {
            line,
            column,
            severity,
            message,
        });
    }
    Ok(diagnostics)
}

fn ensure_no_symlink_components(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| "template path escapes the workspace".to_string())?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        match std::fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(format!(
                    "template path traverses a symlink: {}",
                    current.display()
                ));
            }
            Ok(metadata) if !metadata.is_dir() && current != path => {
                return Err(format!(
                    "template path component is not a directory: {}",
                    current.display()
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

pub fn create_extension_template(
    workspace_root: &Path,
    template: &WorkspaceTemplateContribution,
) -> Result<Vec<PathBuf>, String> {
    if template.files.len() > manifest::MAX_TEMPLATE_FILES {
        return Err("template has too many files".to_string());
    }
    let total_bytes = template
        .files
        .values()
        .fold(0usize, |total, contents| {
            total.saturating_add(contents.len())
        });
    if total_bytes > manifest::MAX_TEMPLATE_BYTES {
        return Err("template is larger than the allowed size".to_string());
    }
    if workspace_root.exists() {
        if !workspace_root.is_dir() {
            return Err("template destination is not a folder".to_string());
        }
        let mut entries = std::fs::read_dir(workspace_root).map_err(|e| e.to_string())?;
        if entries.next().is_some() {
            return Err("template destination must be new or empty".to_string());
        }
    } else {
        std::fs::create_dir_all(workspace_root).map_err(|e| e.to_string())?;
    }
    let canonical_root =
        std::fs::canonicalize(workspace_root).map_err(|e| format!("workspace root: {e}"))?;
    let mut created = Vec::new();
    for folder in &template.folders {
        if !safe_relative_path(folder) {
            return Err(format!("template folder escapes the workspace: {folder}"));
        }
        let path = canonical_root.join(folder.replace('\\', "/"));
        if !path.starts_with(&canonical_root) {
            return Err("template folder escapes the workspace".to_string());
        }
        ensure_no_symlink_components(&canonical_root, &path)?;
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        let canonical = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
        if !canonical.starts_with(&canonical_root) {
            return Err("template folder escapes the workspace".to_string());
        }
        created.push(canonical);
    }
    for (relative, contents) in &template.files {
        if !safe_relative_path(relative) {
            return Err(format!("template file escapes the workspace: {relative}"));
        }
        let path = canonical_root.join(relative.replace('\\', "/"));
        if !path.starts_with(&canonical_root) || path == canonical_root {
            return Err("template path escapes the workspace".to_string());
        }
        ensure_no_symlink_components(&canonical_root, &path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            ensure_no_symlink_components(&canonical_root, parent)?;
            let canonical_parent = std::fs::canonicalize(parent).map_err(|e| e.to_string())?;
            if !canonical_parent.starts_with(&canonical_root) {
                return Err("template path escapes the workspace".to_string());
            }
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    format!("template would overwrite {relative}")
                } else {
                    error.to_string()
                }
            })?;
        use std::io::Write;
        file.write_all(contents.as_bytes()).map_err(|e| e.to_string())?;
        created.push(path);
    }
    Ok(created)
}

pub fn theme_contribution<'a>(
    manifests: &'a [&'a ExtensionManifest],
    theme_id: &str,
) -> Option<(&'a ExtensionManifest, &'a ThemeContribution)> {
    for manifest in manifests {
        for theme in &manifest.contributes.themes {
            if format!("{}:{}", manifest.id(), theme.id) == theme_id {
                return Some((manifest, theme));
            }
        }
    }
    // Older settings stored the bare theme id; keep resolving it when unambiguous.
    for manifest in manifests {
        for theme in &manifest.contributes.themes {
            if theme.id == theme_id {
                return Some((manifest, theme));
            }
        }
    }
    None
}

pub fn icon_theme_mappings<'a>(
    manifests: &'a [&'a ExtensionManifest],
    theme_id: &str,
) -> Vec<(&'a str, &'a str)> {
    for manifest in manifests {
        for theme in &manifest.contributes.icon_themes {
            if format!("{}:{}", manifest.id(), theme.id) == theme_id {
                return theme
                    .mappings
                    .iter()
                    .map(|(pattern, badge)| (pattern.as_str(), badge.as_str()))
                    .collect();
            }
        }
    }
    for manifest in manifests {
        for theme in &manifest.contributes.icon_themes {
            if theme.id == theme_id {
                return theme
                    .mappings
                    .iter()
                    .map(|(pattern, badge)| (pattern.as_str(), badge.as_str()))
                    .collect();
            }
        }
    }
    Vec::new()
}

pub fn language_contributions(
    manifests: &[&ExtensionManifest],
) -> Vec<(String, manifest::LanguageContribution)> {
    let mut languages = Vec::new();
    for manifest in manifests {
        for language in &manifest.contributes.languages {
            languages.push((manifest.id(), language.clone()));
        }
    }
    languages
}

#[derive(Clone, Debug)]
pub struct ContributedGrammar {
    pub language: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    pub fingerprint: String,
    pub grammar: grammar::ExtensionGrammar,
}

impl ContributedGrammar {
    pub fn matches_path(&self, path: &Path) -> bool {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_ascii_lowercase);
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase());
        if let Some(file_name) = file_name.as_deref()
            && self
                .filenames
                .iter()
                .any(|candidate| candidate.eq_ignore_ascii_case(file_name))
        {
            return true;
        }
        extension
            .as_deref()
            .is_some_and(|extension| self.extensions.iter().any(|candidate| candidate == extension))
    }
}

pub fn extension_grammar_for_path<'a>(
    grammars: &'a [ContributedGrammar],
    path: &Path,
) -> Option<&'a ContributedGrammar> {
    grammars.iter().find(|grammar| grammar.matches_path(path))
}

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut hash = 14695981039346656037u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{hash:016x}")
}

pub fn extension_snippets(
    manifests: &[&ExtensionManifest],
    language: &str,
) -> Vec<(String, manifest::SnippetContribution)> {
    let mut snippets = Vec::new();
    for manifest in manifests {
        for snippet in &manifest.contributes.snippets {
            if snippet.language.is_empty()
                || snippet.language.eq_ignore_ascii_case(language)
                || snippet.language == "*"
            {
                snippets.push((manifest.id(), snippet.clone()));
            }
        }
    }
    snippets
}

pub fn extension_templates(
    manifests: &[&ExtensionManifest],
) -> Vec<(String, WorkspaceTemplateContribution)> {
    let mut templates = Vec::new();
    for manifest in manifests {
        for template in &manifest.contributes.workspace_templates {
            templates.push((manifest.id(), template.clone()));
        }
    }
    templates
}

pub fn package_summary(review: &PackageReview) -> String {
    format!(
        "{} v{} by {} - Nova extension",
        review.manifest.display_name(),
        review.manifest.version,
        review.manifest.publisher,
    )
}

pub fn capability_review_lines(review: &PackageReview) -> Vec<String> {
    if review.capabilities.is_empty() {
        return vec!["No privileged capabilities requested".to_string()];
    }
    review
        .capabilities
        .iter()
        .map(|cap| {
            format!(
                "{} - {}{}",
                cap.label(),
                cap.description(),
                if cap.requires_workspace_trust() {
                    " (needs workspace trust)"
                } else {
                    ""
                }
            )
        })
        .collect()
}

fn dependency_satisfied(candidate: &ExtensionManifest, dependency: &str, minimum: &str) -> bool {
    if !candidate.id().eq_ignore_ascii_case(dependency) {
        return false;
    }
    minimum.trim().is_empty()
        || parse_version(&candidate.version) == parse_version(minimum)
        || matches!(
            (parse_version(&candidate.version), parse_version(minimum)),
            (Some(candidate), Some(minimum)) if candidate >= minimum
        )
}

pub fn contribution_list(manifest: &ExtensionManifest) -> Vec<String> {
    let contributes = &manifest.contributes;
    let mut lines = Vec::new();
    if !contributes.commands.is_empty() {
        lines.push(format!("{} command(s)", contributes.commands.len()));
    }
    if !contributes.keybindings.is_empty() {
        lines.push(format!("{} keybinding(s)", contributes.keybindings.len()));
    }
    if !contributes.status_bar.is_empty() {
        lines.push(format!("{} status bar item(s)", contributes.status_bar.len()));
    }
    if !contributes.configuration.properties.is_empty() {
        lines.push(format!(
            "{} setting(s)",
            contributes.configuration.properties.len()
        ));
    }
    if !contributes.languages.is_empty() {
        lines.push(format!("{} language(s)", contributes.languages.len()));
    }
    if !contributes.grammars.is_empty() {
        lines.push(format!("{} grammar(s)", contributes.grammars.len()));
    }
    if !contributes.lsp.is_empty() {
        lines.push(format!("{} language server(s)", contributes.lsp.len()));
    }
    if !contributes.formatters.is_empty() {
        lines.push(format!("{} formatter hook(s)", contributes.formatters.len()));
    }
    if !contributes.external_formatters.is_empty() {
        lines.push(format!(
            "{} external formatter(s)",
            contributes.external_formatters.len()
        ));
    }
    if !contributes.linters.is_empty() {
        lines.push(format!("{} linter hook(s)", contributes.linters.len()));
    }
    if !contributes.themes.is_empty() {
        lines.push(format!("{} theme(s)", contributes.themes.len()));
    }
    if !contributes.icon_themes.is_empty() {
        lines.push(format!("{} icon theme(s)", contributes.icon_themes.len()));
    }
    if !contributes.snippets.is_empty() {
        lines.push(format!("{} snippet(s)", contributes.snippets.len()));
    }
    if !contributes.workspace_templates.is_empty() {
        lines.push(format!(
            "{} workspace template(s)",
            contributes.workspace_templates.len()
        ));
    }
    if !contributes.debug_adapters.is_empty() {
        let configurations: usize = contributes
            .debug_adapters
            .iter()
            .map(|adapter| adapter.launch_configurations.len())
            .sum();
        lines.push(format!(
            "{} debug adapter(s) with {} launch configuration(s)",
            contributes.debug_adapters.len(),
            configurations
        ));
    }
    if !contributes.task_providers.is_empty() {
        let tasks: usize = contributes
            .task_providers
            .iter()
            .map(|provider| provider.tasks.len())
            .sum();
        lines.push(format!(
            "{} task provider(s) with {} task(s)",
            contributes.task_providers.len(),
            tasks
        ));
    }
    if !manifest.dependencies.is_empty() {
        let dependencies = manifest
            .dependencies
            .iter()
            .map(|(id, minimum)| {
                if minimum.trim().is_empty() {
                    id.clone()
                } else {
                    format!("{id} >= {minimum}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("Dependencies: {dependencies}"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova_manager_{}_{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scaffold_extension_runs_commands_format_and_lint_in_sandbox() {
        let root = temp_root("run");
        let package = dev::scaffold_extension(&root, "hello-demo").unwrap();
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.add_marketplace_source(root.clone());
        let scan = manager.scan_marketplace();
        assert!(scan.entries.iter().any(|e| e.id() == "local.hello-demo"));
        manager.install(&package, true, false).unwrap();
        let trusted = true;
        let output = manager
            .run_command("local.hello-demo", "hello-demo.hello", Some(&root), trusted)
            .unwrap();
        assert!(output.contains("hello-demo.hello"), "{output}");
        let logs = manager.registry().logs_for("local.hello-demo");
        assert!(logs.contains("nova_run"), "{logs}");

        // Add formatter/linter contributions in a second package built from the scaffold.
        let package2 = root.join("hookpkg");
        std::fs::create_dir_all(&package2).unwrap();
        let manifest = serde_json::json!({
            "name": "hooks",
            "publisher": "local",
            "version": "0.1.0",
            "main": "guest.wat",
            "capabilities": ["ui"],
            "contributes": {
                "formatters": [{ "language": "txt", "export": "nova_format" }],
                "linters": [{ "language": "txt", "export": "nova_lint" }]
            }
        });
        std::fs::write(
            package2.join("extension.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(package2.join("guest.wat"), dev::SCAFFOLD_WAT).unwrap();
        manager.install(&package2, true, false).unwrap();
        let (ext_id, formatted) = manager
            .format_document("txt", "keep me", None, Some(&root), trusted, None)
            .unwrap()
            .unwrap();
        assert_eq!(ext_id, "local.hooks");
        assert_eq!(formatted, "keep me");
        let (diagnostics, errors) =
            manager.lint_document("txt", "anything", Some(&root), trusted);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(diagnostics.is_empty());

        // Workspace trust disables privileged extensions (scaffold has only `ui`).
        manager.set_enabled("local.hooks", false).unwrap();
        assert!(manager
            .format_document("txt", "keep me", None, Some(&root), trusted, None)
            .unwrap()
            .is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dependencies_gate_activation_and_v2_contributions_are_exposed() {
        let root = temp_root("deps");
        let make_package = |dir_name: &str, manifest: serde_json::Value| -> PathBuf {
            let dir = root.join(dir_name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("extension.json"),
                serde_json::to_vec_pretty(&manifest).unwrap(),
            )
            .unwrap();
            dir
        };
        let base_010 = make_package(
            "base-010",
            serde_json::json!({
                "name": "base",
                "publisher": "local",
                "version": "0.1.0",
                "apiVersion": 2,
                "capabilities": [],
                "contributes": { "commands": [{ "command": "local.base.ping", "title": "Ping" }] }
            }),
        );
        let base_020 = make_package(
            "base-020",
            serde_json::json!({
                "name": "base",
                "publisher": "local",
                "version": "0.2.0",
                "apiVersion": 2,
                "capabilities": [],
                "contributes": { "commands": [{ "command": "local.base.ping", "title": "Ping" }] }
            }),
        );
        let child = make_package(
            "child",
            serde_json::json!({
                "name": "child",
                "publisher": "local",
                "version": "1.0.0",
                "apiVersion": 2,
                "capabilities": ["process"],
                "dependencies": { "local.base": "0.2.0" },
                "contributes": {
                    "commands": [{ "command": "local.child.run", "title": "Run" }],
                    "debugAdapters": [{
                        "id": "child-dap",
                        "label": "Child DAP",
                        "languages": ["sample"],
                        "command": "child-dap",
                        "launchConfigurations": [{ "name": "Child: launch", "request": "launch" }]
                    }],
                    "taskProviders": [{
                        "id": "child-tasks",
                        "label": "Child Tasks",
                        "languages": ["sample"],
                        "tasks": [{ "name": "Child: build", "command": "childc" }]
                    }]
                }
            }),
        );
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&base_010, true, false).unwrap();
        manager.install(&child, true, false).unwrap();

        let ids = |manager: &ExtensionManager, trusted: bool| {
            manager
                .active_extensions(trusted)
                .into_iter()
                .map(|ext| ext.id())
                .collect::<Vec<_>>()
        };
        let active_ids = ids(&manager, true);
        assert!(active_ids.contains(&"local.base".to_string()), "{active_ids:?}");
        assert!(!active_ids.contains(&"local.child".to_string()), "{active_ids:?}");
        assert!(manager.debug_adapters(true).is_empty());
        let child_manifest = manager
            .registry()
            .installed()
            .find(|ext| ext.id() == "local.child")
            .unwrap()
            .manifest
            .clone();
        let status = manager.dependency_status(&child_manifest);
        assert_eq!(status.len(), 1);
        assert!(!status[0].2, "{status:?}");
        assert!(status[0].3.contains("requires >= 0.2.0"), "{status:?}");

        manager.install(&base_020, true, false).unwrap();
        let active_ids = ids(&manager, true);
        assert!(active_ids.contains(&"local.child".to_string()), "{active_ids:?}");
        let adapters = manager.debug_adapters(true);
        assert_eq!(adapters.len(), 1);
        assert_eq!(adapters[0].0, "local.child");
        assert_eq!(adapters[0].1.id, "child-dap");
        let providers = manager.task_providers(true);
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].1.tasks[0].name, "Child: build");
        let status = manager.dependency_status(&child_manifest);
        assert!(status[0].2 && status[0].3.contains("0.2.0 installed"), "{status:?}");
        let lines = contribution_list(&child_manifest);
        assert!(lines.iter().any(|line| line.contains("debug adapter(s) with 1 launch configuration(s)")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("task provider(s) with 1 task(s)")), "{lines:?}");
        assert!(lines.iter().any(|line| line.contains("Dependencies: local.base >= 0.2.0")), "{lines:?}");

        // Process capability requires a trusted workspace.
        let untrusted = ids(&manager, false);
        assert!(!untrusted.contains(&"local.child".to_string()), "{untrusted:?}");
        manager.set_enabled("local.base", false).unwrap();
        let active_ids = ids(&manager, true);
        assert!(!active_ids.contains(&"local.child".to_string()), "{active_ids:?}");
        let status = manager.dependency_status(&child_manifest);
        assert!(!status[0].2 && status[0].3.contains("disabled"), "{status:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn crashing_extension_does_not_break_manager() {
        let root = temp_root("crash");
        let package = root.join("crashpkg");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("extension.json"),
            serde_json::to_vec(&serde_json::json!({
                "name": "crash",
                "publisher": "local",
                "version": "0.1.0",
                "main": "guest.wat",
                "capabilities": [],
                "contributes": { "commands": [{ "command": "crash.run", "title": "Crash" }] }
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            package.join("guest.wat"),
            r#"(module (memory (export "memory") 1)
                (func (export "nova_alloc") (param i32) (result i32) (i32.const 16))
                (func (export "nova_run") (param i32 i32) (result i64) unreachable))"#,
        )
        .unwrap();
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&package, true, false).unwrap();
        let err = manager
            .run_command("local.crash", "crash.run", Some(&root), true)
            .unwrap_err();
        assert!(err.contains("isolated"), "{err}");
        assert!(manager.registry().logs_for("local.crash").contains("ERROR"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lint_output_parsing_is_bounded_and_lenient() {
        let parsed = parse_lint_output(
            r#"[{"line":3,"column":2,"severity":"error","message":"bad"},{"message":"warn default"},{"severity":2,"message":"numeric"}]"#,
        )
        .unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].line, 3);
        assert_eq!(parsed[1].line, 1);
        assert_eq!(parsed[2].severity, "warning");
        assert!(parse_lint_output("not json").is_err());
    }

    #[test]
    fn bundled_examples_validate_and_sample_extension_runs() {
        let examples = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/extensions");
        let sample_dir = examples.join("nova-samples");
        let loaded = manifest::load_manifest_from_dir(&sample_dir).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert!(loaded.manifest.validate().is_empty());
        assert_eq!(loaded.manifest.display_name, "Nova Samples");
        assert_eq!(loaded.manifest.contributes.status_bar[0].id, "samples-hello");
        assert_eq!(loaded.manifest.contributes.languages[0].line_comment.as_deref(), Some("#"));
        assert_eq!(loaded.manifest.contributes.themes[0].id, "nova-samples-dark");
        assert_eq!(loaded.manifest.contributes.icon_themes[0].id, "nova-samples-icons");
        assert_eq!(loaded.manifest.contributes.snippets[0].prefix, "hello");
        assert_eq!(loaded.manifest.contributes.workspace_templates[0].files.len(), 2);

        let markdown_dir = examples.join("markdown-preview");
        let markdown = manifest::load_manifest_from_dir(&markdown_dir).unwrap();
        assert_eq!(markdown.manifest.api_version, manifest::EXTENSION_API_VERSION);
        assert!(markdown.warnings.is_empty(), "{:?}", markdown.warnings);
        assert_eq!(markdown.manifest.id(), "nova.markdown-preview");
        assert_eq!(markdown.manifest.display_name, "Markdown Preview");
        assert!(markdown.manifest.validate().is_empty(), "{:?}", markdown.manifest.validate());
        assert_eq!(markdown.manifest.main.as_deref(), Some("./extension.js"));
        assert_eq!(markdown.manifest.capabilities, vec![Capability::Ui]);
        assert_eq!(markdown.manifest.contributes.commands.len(), 4);
        assert_eq!(markdown.manifest.contributes.keybindings.len(), 2);
        assert_eq!(markdown.manifest.contributes.menus.len(), 5);

        let rust_dir = examples.join("nova-rust");
        let rust = manifest::load_manifest_from_dir(&rust_dir).unwrap();
        assert_eq!(rust.manifest.id(), "nova.rust");
        assert!(rust.manifest.validate().is_empty(), "{:?}", rust.manifest.validate());
        assert_eq!(rust.manifest.capabilities, vec![Capability::Ui, Capability::Process]);
        assert_eq!(rust.manifest.contributes.commands.len(), 8);
        assert_eq!(rust.manifest.contributes.menus.len(), 4);
        assert!(!rust.manifest.contributes.snippets.is_empty());
        assert!(rust.manifest.contributes.snippets.iter().all(|snippet| snippet.language == "rust"));

        let python_dir = examples.join("nova-python");
        let python = manifest::load_manifest_from_dir(&python_dir).unwrap();
        assert_eq!(python.manifest.id(), "nova.python");
        assert!(python.manifest.validate().is_empty(), "{:?}", python.manifest.validate());
        assert_eq!(python.manifest.capabilities, vec![Capability::Ui, Capability::Process]);
        assert_eq!(python.manifest.contributes.commands.len(), 8);
        assert_eq!(python.manifest.contributes.menus.len(), 4);
        assert!(!python.manifest.contributes.snippets.is_empty());
        assert!(python.manifest.contributes.snippets.iter().all(|snippet| snippet.language == "python"));

        let root = temp_root("bundled_examples");
        let mut manager = ExtensionManager::new(root.join("registry"));
        let scan = manager.scan_marketplace();
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert!(scan.entries.iter().any(|entry| entry.id() == "nova.nova-samples"));
        assert!(scan.entries.iter().any(|entry| entry.id() == "nova.markdown-preview"));
        assert!(scan.entries.iter().any(|entry| entry.id() == "nova.rust"));
        assert!(scan.entries.iter().any(|entry| entry.id() == "nova.python"));
        manager.install(&sample_dir, true, false).unwrap();
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let output = manager
            .run_command("nova.nova-samples", "samples.hello", Some(&workspace), true)
            .unwrap();
        assert!(output.contains("samples.hello"), "{output}");
        let (extension, formatted) = manager
            .format_document("sample", "keep me", None, Some(&workspace), true, None)
            .unwrap()
            .unwrap();
        assert_eq!(extension, "nova.nova-samples");
        assert_eq!(formatted, "keep me");
        let (diagnostics, errors) = manager.lint_document("sample", "anything", Some(&workspace), true);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(diagnostics.is_empty());

        let sample_grammars = manager.loaded_grammars(true);
        assert_eq!(sample_grammars.len(), 1);
        assert_eq!(sample_grammars[0].grammar.language, "sample");
        assert!(sample_grammars[0].matches_path(Path::new("src/main.sample")));
        let mut highlighter = crate::syntax::SyntaxHighlighter::default();
        highlighter.set_extension_grammars(sample_grammars);
        let spans = highlighter
            .highlight_path(Some(Path::new("src/main.sample")), "# note\nprint(\"hi\")\nfn greet()")
            .unwrap();
        assert!(spans[0].iter().any(|span| span.kind == crate::syntax::HighlightKind::Comment));
        for kind in [
            crate::syntax::HighlightKind::Keyword,
            crate::syntax::HighlightKind::String,
            crate::syntax::HighlightKind::Function,
        ] {
            assert!(
                spans[1..].iter().flatten().any(|span| span.kind == kind),
                "missing {kind:?}"
            );
        }

        assert_eq!(manager.loaded_grammars(true).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fresh_profile_enables_bundled_language_extensions_offline() {
        let root = temp_root("fresh_bundled_languages");
        let manager = ExtensionManager::new_with_bundled(root.join("registry"));
        let expected = [
            "nova.markdown-preview",
            "nova.rust",
            "nova.python",
            "nova.web",
            "nova.systems",
            "nova.scripting",
        ];
        for id in expected {
            let installed = manager
                .registry()
                .get(id)
                .unwrap_or_else(|| panic!("bundled extension {id} was not seeded"));
            assert!(installed.enabled, "bundled extension {id} should start enabled");
        }
        assert_eq!(manager.registry().installed().count(), expected.len());

        let manifests = manager.enabled_manifests();
        let languages = language_contributions(&manifests);
        for language in [
            "rust", "python", "javascript", "typescript", "markdown", "c", "go", "bash", "yaml",
        ] {
            assert!(
                languages.iter().any(|(_, contribution)| contribution.id == language),
                "missing bundled language contribution `{language}`"
            );
        }
        let grammars = manager.loaded_grammars(true);
        for path in ["src/main.rs", "app.py", "web/index.ts", "cmd/main.go", "notes.md"] {
            assert!(
                extension_grammar_for_path(&grammars, Path::new(path)).is_some(),
                "missing bundled grammar for {path}"
            );
        }

        drop(manager);
        let restarted = ExtensionManager::new_with_bundled(root.join("registry"));
        assert_eq!(restarted.registry().installed().count(), expected.len());
        assert!(restarted.enabled_manifests().len() >= expected.len());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn extension_theme_and_icon_ids_are_qualified_but_legacy_ids_resolve() {
        let manifest: ExtensionManifest = serde_json::from_value(serde_json::json!({
            "name": "themed",
            "publisher": "acme",
            "version": "1.0.0",
            "contributes": {
                "themes": [{ "id": "dark", "label": "Acme Dark", "base": "dark", "colors": { "background": "#101010" } }],
                "iconThemes": [{ "id": "icons", "label": "Acme Icons", "mappings": { "rs": "RS" } }]
            }
        }))
        .unwrap();
        let manifests = vec![&manifest];
        let (owner, theme) = theme_contribution(&manifests, "acme.themed:dark").unwrap();
        assert_eq!(owner.id(), "acme.themed");
        assert_eq!(theme.label, "Acme Dark");
        assert_eq!(
            theme_contribution(&manifests, "dark").map(|(_, theme)| theme.label.as_str()),
            Some("Acme Dark")
        );
        assert!(theme_contribution(&manifests, "other:dark").is_none());
        assert_eq!(
            icon_theme_mappings(&manifests, "acme.themed:icons"),
            vec![("rs", "RS")]
        );
        assert_eq!(icon_theme_mappings(&manifests, "icons"), vec![("rs", "RS")]);
        assert!(icon_theme_mappings(&manifests, "missing").is_empty());
    }

    #[test]
    fn extension_workspace_templates_stay_inside_workspace() {
        let root = temp_root("template");
        let mut template = WorkspaceTemplateContribution {
            id: "demo".to_string(),
            label: "Demo".to_string(),
            description: String::new(),
            files: std::collections::BTreeMap::new(),
            folders: vec!["src".to_string()],
        };
        template.files.insert("src/main.py".to_string(), "print('hi')\n".to_string());
        let created = create_extension_template(&root, &template).unwrap();
        assert!(root.join("src/main.py").is_file());
        assert_eq!(created.len(), 2);
        assert!(create_extension_template(&root, &template).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
