use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::manifest::{
    Capability, LoadedManifest, load_manifest_from_dir, version_is_newer,
};
use super::signature::{SIGNATURE_FILE, SignatureStatus, TrustStore, verify_package};

const MAX_INSTALLED_FILES: usize = 4096;
const MAX_INSTALLED_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct InstalledExtension {
    pub manifest: super::manifest::ExtensionManifest,
    pub warnings: Vec<String>,
    pub path: PathBuf,
    pub enabled: bool,
    pub signature: SignatureStatus,
    pub dev: bool,
}

impl InstalledExtension {
    pub fn id(&self) -> String {
        self.manifest.id()
    }

    pub fn version(&self) -> &str {
        &self.manifest.version
    }

    pub fn active(&self, workspace_trusted: bool) -> bool {
        self.enabled
            && self
                .manifest
                .activation_allowed(workspace_trusted)
            && (!self.manifest.contributes.is_empty()
                || self
                    .manifest
                    .main
                    .as_deref()
                    .is_some_and(super::manifest::is_javascript_entry_point))
    }
}

#[derive(Debug, Clone)]
pub struct PackageReview {
    pub manifest: super::manifest::ExtensionManifest,
    pub warnings: Vec<String>,
    pub signature: SignatureStatus,
    pub path: PathBuf,
    pub capabilities: Vec<Capability>,
}

impl PackageReview {
    pub fn id(&self) -> String {
        self.manifest.id()
    }

    pub fn installable(&self, allow_unsigned: bool) -> bool {
        self.signature.installable(allow_unsigned)
    }
}

#[derive(Debug, Clone)]
pub struct MarketplaceScan {
    pub entries: Vec<PackageReview>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct RegistryState {
    #[serde(default)]
    disabled: BTreeSet<String>,
    #[serde(default)]
    configuration: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    #[serde(default)]
    dev_links: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Clone)]
pub struct DevLink {
    pub path: PathBuf,
    pub modified: SystemTime,
}

pub struct ExtensionRegistry {
    root: PathBuf,
    trust: TrustStore,
    state: RegistryState,
    installed: BTreeMap<String, InstalledExtension>,
    dev_links: BTreeMap<String, DevLink>,
    log_lines: Vec<String>,
    #[cfg(test)]
    fail_post_install_validation: bool,
}

impl ExtensionRegistry {
    pub fn new(root: PathBuf) -> Self {
        let mut registry = Self {
            root,
            trust: TrustStore::default(),
            state: RegistryState::default(),
            installed: BTreeMap::new(),
            dev_links: BTreeMap::new(),
            log_lines: Vec::new(),
            #[cfg(test)]
            fail_post_install_validation: false,
        };
        registry.load();
        registry
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn install_root(&self) -> PathBuf {
        self.root.join("installed")
    }

    pub fn marketplace_root(&self) -> PathBuf {
        self.root.join("marketplace")
    }

    fn trust_path(&self) -> PathBuf {
        self.root.join("trusted_keys.json")
    }

    fn state_path(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn load(&mut self) {
        self.trust = TrustStore::load(&self.trust_path());
        self.state = std::fs::read(self.state_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        self.restore_dev_links();
        self.reload_installed();
    }

    fn restore_dev_links(&mut self) {
        let saved = self.state.dev_links.clone();
        self.dev_links.clear();
        for (id, path) in saved {
            if !path.is_dir() {
                continue;
            }
            let modified = directory_modified(&path);
            self.dev_links.insert(id, DevLink { path, modified });
        }
    }

    fn save_state(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.state).map_err(|e| e.to_string())?;
        let _ = std::fs::create_dir_all(&self.root);
        std::fs::write(self.state_path(), json).map_err(|e| e.to_string())
    }

    fn reload_installed(&mut self) {
        let dev_paths: BTreeMap<String, PathBuf> = self
            .dev_links
            .iter()
            .map(|(id, link)| (id.clone(), link.path.clone()))
            .collect();
        let mut installed = BTreeMap::new();
        if let Ok(read_dir) = std::fs::read_dir(self.install_root()) {
            for entry in read_dir.flatten() {
                if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                let path = entry.path();
                let Ok(loaded) = load_manifest_from_dir(&path) else {
                    continue;
                };
                let id = loaded.manifest.id();
                let enabled = !self.state.disabled.contains(&id);
                let signature = verify_package(&path, &self.trust);
                installed.insert(
                    id,
                    InstalledExtension {
                        manifest: loaded.manifest,
                        warnings: loaded.warnings,
                        path,
                        enabled,
                        signature,
                        dev: false,
                    },
                );
            }
        }
        for (id, path) in dev_paths {
            if let Ok(loaded) = load_manifest_from_dir(&path) {
                let enabled = !self.state.disabled.contains(&id);
                let signature = verify_package(&path, &self.trust);
                installed.insert(
                    id,
                    InstalledExtension {
                        manifest: loaded.manifest,
                        warnings: loaded.warnings,
                        path,
                        enabled,
                        signature,
                        dev: true,
                    },
                );
            }
        }
        self.installed = installed;
    }

    pub fn refresh(&mut self) {
        self.trust = TrustStore::load(&self.trust_path());
        self.state = std::fs::read(self.state_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        self.restore_dev_links();
        self.reload_installed();
    }

    pub fn installed(&self) -> impl Iterator<Item = &InstalledExtension> {
        self.installed.values()
    }

    pub fn get(&self, id: &str) -> Option<&InstalledExtension> {
        self.installed.get(id)
    }

    pub fn dev_links(&self) -> Vec<(String, PathBuf)> {
        self.dev_links
            .iter()
            .map(|(id, link)| (id.clone(), link.path.clone()))
            .collect()
    }

    pub fn configuration_values(&self, extension_id: &str) -> BTreeMap<String, serde_json::Value> {
        let mut values = BTreeMap::new();
        if let Some(extension) = self.installed.get(extension_id) {
            for (key, schema) in &extension.manifest.contributes.configuration.properties {
                if let Some(default) = &schema.default {
                    values.insert(key.clone(), default.clone());
                }
            }
        }
        if let Some(saved) = self.state.configuration.get(extension_id) {
            for (key, value) in saved {
                values.insert(key.clone(), value.clone());
            }
        }
        values
    }

    pub fn set_configuration_value(
        &mut self,
        extension_id: &str,
        key: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        let Some(extension) = self.installed.get(extension_id) else {
            return Err(format!("extension `{extension_id}` is not installed"));
        };
        let Some(schema) = extension
            .manifest
            .contributes
            .configuration
            .properties
            .get(key)
        else {
            return Err(format!("extension `{extension_id}` has no setting `{key}`"));
        };
        validate_config_value(key, schema, &value)?;
        self.state
            .configuration
            .entry(extension_id.to_string())
            .or_default()
            .insert(key.to_string(), value);
        self.save_state()
    }

    pub fn reset_configuration(&mut self, extension_id: &str) -> Result<(), String> {
        self.state.configuration.remove(extension_id);
        self.save_state()
    }

    pub fn review_package(&self, path: &Path) -> Result<PackageReview, String> {
        let source = std::fs::canonicalize(path).map_err(|e| format!("package path: {e}"))?;
        let loaded: LoadedManifest = load_manifest_from_dir(&source)?;
        let errors = loaded.manifest.validate();
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        let signature = verify_package(&source, &self.trust);
        let capabilities = loaded.manifest.capabilities.clone();
        Ok(PackageReview {
            manifest: loaded.manifest,
            warnings: loaded.warnings,
            signature,
            path: source,
            capabilities,
        })
    }

    pub fn scan_marketplace(&self, extra_dirs: &[PathBuf]) -> MarketplaceScan {
        let mut roots = vec![self.marketplace_root()];
        roots.extend(extra_dirs.iter().cloned());
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        for root in roots {
            if !root.is_dir() {
                continue;
            }
            if root.join("extension.json").is_file() {
                push_review(self, &root, &mut entries, &mut errors, &mut seen);
                continue;
            }
            let Ok(read_dir) = std::fs::read_dir(&root) else {
                continue;
            };
            let mut candidates: Vec<PathBuf> = read_dir
                .flatten()
                .filter(|entry| entry.file_type().map(|t| t.is_dir()).unwrap_or(false))
                .map(|entry| entry.path())
                .filter(|path| {
                    !path
                        .file_name()
                        .map(|n| n.to_string_lossy().starts_with('.'))
                        .unwrap_or(false)
                })
                .collect();
            candidates.sort();
            for candidate in candidates {
                push_review(self, &candidate, &mut entries, &mut errors, &mut seen);
            }
        }
        MarketplaceScan { entries, errors }
    }

    pub fn install(
        &mut self,
        source: &Path,
        allow_unsigned: bool,
        trust_signer: bool,
    ) -> Result<String, String> {
        let source = std::fs::canonicalize(source).map_err(|e| format!("package path: {e}"))?;
        if source.starts_with(std::fs::canonicalize(self.install_root()).unwrap_or_else(|_| self.install_root())) {
            return Err("package is already installed; copy it to the marketplace folder to reinstall".to_string());
        }
        let review = self.review_package(&source)?;
        if trust_signer {
            if let SignatureStatus::SignedUntrusted { .. } = &review.signature {
                let read = std::fs::read(source.join(SIGNATURE_FILE))
                    .map_err(|e| format!("signature file: {e}"))?;
                let metadata: super::signature::SignatureMetadata =
                    serde_json::from_slice(&read).map_err(|e| e.to_string())?;
                let label = format!("{} ({})", review.manifest.display_name(), review.manifest.publisher);
                self.trust.trust(&metadata.public_key, &label)?;
                self.trust.save(&self.trust_path())?;
            }
        }
        let verified_signature = verify_package(&source, &self.trust);
        if !verified_signature.installable(allow_unsigned) {
            let reason = match verified_signature {
                SignatureStatus::SignedUntrusted { key_id } => {
                    format!("signed by untrusted key {key_id}; trust the signer before installing")
                }
                SignatureStatus::Invalid(reason) => format!("signature verification failed: {reason}"),
                other => format!("{} is not allowed by the current install policy", other.label()),
            };
            return Err(reason);
        }
        let id = review.id();
        validate_extension_id(&id)?;
        let destination = self.install_root().join(&id);
        let temp = self
            .install_root()
            .join(format!(".tmp-{id}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
        let copy_result = copy_package_tree(&source, &temp, 0, &mut 0);
        if let Err(err) = copy_result {
            let _ = std::fs::remove_dir_all(&temp);
            return Err(err);
        }
        let copied_signature = verify_package(&temp, &self.trust);
        if !copied_signature.installable(allow_unsigned) {
            let _ = std::fs::remove_dir_all(&temp);
            return Err(format!(
                "copied package failed signature verification: {}",
                copied_signature.label()
            ));
        }
        let backup = self
            .install_root()
            .join(format!(".old-{id}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&backup);
        let had_existing = destination.exists();
        if had_existing {
            if let Err(err) = std::fs::rename(&destination, &backup) {
                let _ = std::fs::remove_dir_all(&temp);
                return Err(format!("replace existing extension failed: {err}"));
            }
        }
        if let Err(err) = std::fs::rename(&temp, &destination) {
            if had_existing {
                let _ = std::fs::rename(&backup, &destination);
            }
            let _ = std::fs::remove_dir_all(&temp);
            return Err(format!("install failed: {err}"));
        }
        // Keep any prior enabled/disabled choice across updates.
        if let Err(error) = self.save_state() {
            rollback_swap(&destination, &backup, had_existing);
            self.reload_installed();
            return Err(format!("could not persist extension state: {error}"));
        }
        self.reload_installed();
        #[cfg(test)]
        let validation_ok = if self.fail_post_install_validation {
            self.fail_post_install_validation = false;
            false
        } else {
            installed_package_is_valid(&destination, &id, &review.manifest.version)
                && self
                    .get(&id)
                    .is_some_and(|ext| ext.version() == review.manifest.version)
        };
        #[cfg(not(test))]
        let validation_ok = installed_package_is_valid(&destination, &id, &review.manifest.version)
            && self
                .get(&id)
                .is_some_and(|ext| ext.version() == review.manifest.version);
        if !validation_ok {
            rollback_swap(&destination, &backup, had_existing);
            self.reload_installed();
            let outcome = if had_existing {
                "restored the previously installed version"
            } else {
                "removed the incomplete install"
            };
            self.append_log(
                &id,
                &[format!(
                    "Install of {} v{} failed validation; {outcome}",
                    review.manifest.display_name(),
                    review.manifest.version
                )],
            );
            return Err(format!(
                "installed package {} v{} failed validation; {outcome}",
                review.manifest.display_name(),
                review.manifest.version
            ));
        }
        if had_existing {
            let _ = std::fs::remove_dir_all(&backup);
        }
        let version = self
            .get(&id)
            .map(|ext| ext.version().to_string())
            .unwrap_or_else(|| review.manifest.version.clone());
        self.append_log(
            &id,
            &[format!(
                "Installed {} v{} from {}",
                review.manifest.display_name(),
                version,
                source.display()
            )],
        );
        Ok(format!("Installed {} v{version}", review.manifest.display_name()))
    }

    pub fn uninstall(&mut self, id: &str) -> Result<(), String> {
        validate_extension_id(id)?;
        let Some(ext) = self.installed.get(id).cloned() else {
            return Err(format!("extension `{id}` is not installed"));
        };
        if ext.dev {
            self.dev_links.remove(id);
            self.state.dev_links.remove(id);
        } else {
            let path = self.install_root().join(id);
            if path.exists() {
                std::fs::remove_dir_all(&path).map_err(|e| format!("uninstall failed: {e}"))?;
            }
        }
        self.state.disabled.remove(id);
        self.state.configuration.remove(id);
        self.save_state()?;
        self.reload_installed();
        self.append_log(id, &[format!("Uninstalled {}", ext.manifest.display_name())]);
        Ok(())
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        validate_extension_id(id)?;
        if !self.installed.contains_key(id) {
            return Err(format!("extension `{id}` is not installed"));
        }
        if enabled {
            self.state.disabled.remove(id);
        } else {
            self.state.disabled.insert(id.to_string());
        }
        self.save_state()?;
        self.reload_installed();
        Ok(())
    }

    #[cfg(test)]
    pub fn trust_key(&mut self, public_key_hex: &str, name: &str) -> Result<String, String> {
        let key_id = self.trust.trust(public_key_hex, name)?;
        self.trust.save(&self.trust_path())?;
        self.reload_installed();
        Ok(key_id)
    }

    pub fn link_dev(&mut self, path: &Path) -> Result<String, String> {
        let path = std::fs::canonicalize(path).map_err(|e| format!("dev path: {e}"))?;
        let loaded = load_manifest_from_dir(&path)?;
        let errors = loaded.manifest.validate();
        if !errors.is_empty() {
            return Err(errors.join("; "));
        }
        let id = loaded.manifest.id();
        let modified = directory_modified(&path);
        self.state.dev_links.insert(id.clone(), path.clone());
        self.state.disabled.remove(&id);
        if let Err(error) = self.save_state() {
            self.state.dev_links.remove(&id);
            return Err(error);
        }
        self.dev_links.insert(
            id.clone(),
            DevLink {
                path,
                modified,
            },
        );
        self.reload_installed();
        self.append_log(&id, &["Linked development extension for hot reload".to_string()]);
        Ok(id)
    }

    pub fn unlink_dev(&mut self, id: &str) -> Result<(), String> {
        let Some(ext) = self.installed.get(id).cloned() else {
            return Err(format!("extension `{id}` is not installed"));
        };
        if !ext.dev {
            return Err(format!("extension `{id}` is not a development link"));
        }
        self.dev_links.remove(id);
        self.state.dev_links.remove(id);
        self.state.disabled.remove(id);
        self.save_state()?;
        self.reload_installed();
        self.append_log(
            id,
            &[format!("Removed development link for {}", ext.manifest.display_name())],
        );
        Ok(())
    }

    pub fn dev_reload_if_changed(&mut self) -> Vec<String> {
        let mut changed = Vec::new();
        let ids: Vec<String> = self.dev_links.keys().cloned().collect();
        for id in ids {
            let Some(link) = self.dev_links.get(&id) else {
                continue;
            };
            let modified = directory_modified(&link.path);
            if modified > link.modified {
                changed.push(id);
            }
        }
        if !changed.is_empty() {
            for id in &changed {
                if let Some(link) = self.dev_links.get(id) {
                    let modified = directory_modified(&link.path);
                    self.dev_links.insert(
                        id.clone(),
                        DevLink {
                            path: link.path.clone(),
                            modified,
                        },
                    );
                }
                self.append_log(id, &["Hot reloaded development extension".to_string()]);
            }
            self.reload_installed();
        }
        changed
    }

    pub fn append_log(&mut self, extension_id: &str, lines: &[String]) {
        let path = self
            .root
            .join("logs")
            .join(format!("{}.log", sanitize_log_name(extension_id)));
        let mut text = String::new();
        for line in lines {
            let entry = format!("[{extension_id}] {line}");
            self.log_lines.push(entry.clone());
            text.push_str(&entry);
            text.push('\n');
        }
        if self.log_lines.len() > 2000 {
            let excess = self.log_lines.len() - 2000;
            self.log_lines.drain(0..excess);
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            use std::io::Write;
            let _ = file.write_all(text.as_bytes());
        }
    }

    pub fn recent_logs(&self) -> &[String] {
        &self.log_lines
    }

    pub fn logs_for(&self, extension_id: &str) -> String {
        std::fs::read_to_string(
            self.root
                .join("logs")
                .join(format!("{}.log", sanitize_log_name(extension_id))),
        )
        .unwrap_or_default()
    }

    pub fn clear_logs(&mut self) {
        self.log_lines.clear();
        if let Ok(read_dir) = std::fs::read_dir(self.root.join("logs")) {
            for entry in read_dir.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    pub fn update_available(&self, review: &PackageReview) -> bool {
        self.installed
            .get(&review.id())
            .map(|installed| version_is_newer(&review.manifest.version, installed.version()))
            .unwrap_or(false)
    }

    pub fn active_manifests(
        &self,
        workspace_trusted: bool,
    ) -> Vec<&super::manifest::ExtensionManifest> {
        self.installed
            .values()
            .filter(|ext| ext.active(workspace_trusted))
            .map(|ext| &ext.manifest)
            .collect()
    }
}

fn installed_package_is_valid(destination: &Path, id: &str, version: &str) -> bool {
    match load_manifest_from_dir(destination) {
        Ok(loaded) => {
            loaded.manifest.id() == id
                && loaded.manifest.version == version
                && loaded.manifest.validate().is_empty()
        }
        Err(_) => false,
    }
}

fn rollback_swap(destination: &Path, backup: &Path, had_existing: bool) {
    let _ = std::fs::remove_dir_all(destination);
    if had_existing && backup.exists() {
        let _ = std::fs::rename(backup, destination);
    } else if backup.exists() {
        let _ = std::fs::remove_dir_all(backup);
    }
}

fn push_review(
    registry: &ExtensionRegistry,
    path: &Path,
    entries: &mut Vec<PackageReview>,
    errors: &mut Vec<String>,
    seen: &mut BTreeSet<String>,
) {
    match registry.review_package(path) {
        Ok(review) => {
            let id = review.id();
            if seen.insert(id) {
                entries.push(review);
            }
        }
        Err(err) => errors.push(format!("{}: {err}", path.display())),
    }
}

fn validate_config_value(
    key: &str,
    schema: &super::manifest::ConfigPropertySchema,
    value: &serde_json::Value,
) -> Result<(), String> {
    let kinds = schema.allowed_types();
    if value.is_null() {
        if kinds.is_empty()
            || kinds.contains(&"null")
            || schema.default.as_ref().is_some_and(serde_json::Value::is_null)
        {
            return Ok(());
        }
        return Err(format!("setting `{key}` cannot be null"));
    }
    let matched_kind = kinds.iter().copied().find(|kind| match *kind {
        "" => true,
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "number" | "integer" => value.is_number(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => false,
    });
    let kind = matched_kind.unwrap_or(schema.kind.as_str());
    match kind {
        "string" => {
            let Some(text) = value.as_str() else {
                return Err(format!("setting `{key}` must be a string"));
            };
            if !schema.enum_values.is_empty()
                && !schema.enum_values.iter().any(|allowed| allowed == value)
            {
                return Err(format!("setting `{key}` must be one of the allowed values"));
            }
            if text.len() > 16_384 {
                return Err(format!("setting `{key}` is too long"));
            }
        }
        "boolean" => {
            if !value.is_boolean() {
                return Err(format!("setting `{key}` must be true or false"));
            }
        }
        "number" | "integer" => {
            let Some(number) = value.as_f64() else {
                return Err(format!("setting `{key}` must be a number"));
            };
            if kind == "integer" && number.fract() != 0.0 {
                return Err(format!("setting `{key}` must be an integer"));
            }
            if let Some(min) = schema.minimum
                && number < min
            {
                return Err(format!("setting `{key}` must be at least {min}"));
            }
            if let Some(max) = schema.maximum
                && number > max
            {
                return Err(format!("setting `{key}` must be at most {max}"));
            }
        }
        "array" => {
            let Some(items) = value.as_array() else {
                return Err(format!("setting `{key}` must be a JSON array"));
            };
            if items.len() > 256 {
                return Err(format!("setting `{key}` has too many entries"));
            }
        }
        "object" => {
            if !value.is_object() {
                return Err(format!("setting `{key}` must be a JSON object"));
            }
        }
        _ => {
            if value.is_null() {
                return Err(format!("setting `{key}` cannot be null"));
            }
        }
    }
    Ok(())
}

fn validate_extension_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 120
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
        || id.contains(':')
    {
        return Err(format!("invalid extension id `{id}`"));
    }
    Ok(())
}

fn sanitize_log_name(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn copy_package_tree(
    source: &Path,
    destination: &Path,
    relative_depth: usize,
    files: &mut usize,
) -> Result<(), String> {
    if relative_depth > 16 {
        return Err("extension package directory nesting is too deep".to_string());
    }
    let read_dir = std::fs::read_dir(source).map_err(|e| e.to_string())?;
    for entry in read_dir {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str == "target" {
            continue;
        }
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_symlink() {
            return Err(format!("symlinks are not allowed in extension packages: {name_str}"));
        }
        let target = destination.join(&name);
        if file_type.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            copy_package_tree(&entry.path(), &target, relative_depth + 1, files)?;
        } else if file_type.is_file() {
            *files += 1;
            if *files > MAX_INSTALLED_FILES {
                return Err("extension package has too many files".to_string());
            }
            let metadata = entry.metadata().map_err(|e| e.to_string())?;
            if metadata.len() > MAX_INSTALLED_BYTES {
                return Err("extension package file is too large".to_string());
            }
            std::fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
        } else {
            return Err(format!("unsupported file type in package: {name_str}"));
        }
    }
    Ok(())
}

pub fn directory_modified(root: &Path) -> SystemTime {
    let mut latest = SystemTime::UNIX_EPOCH;
    let Ok(read_dir) = std::fs::read_dir(root) else {
        return latest;
    };
    for entry in read_dir.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str == "target" {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let nested = directory_modified(&entry.path());
            if nested > latest {
                latest = nested;
            }
        } else if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
            if modified > latest {
                latest = modified;
            }
        }
    }
    if let Ok(meta) = std::fs::metadata(root).and_then(|m| m.modified()) {
        if meta > latest {
            latest = meta;
        }
    }
    latest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova_registry_{}_{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_package(dir: &Path, name: &str, version: &str, command: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let manifest = serde_json::json!({
            "name": name,
            "publisher": "testpub",
            "displayName": "Test Extension",
            "version": version,
            "capabilities": ["workspaceRead"],
            "contributes": {
                "commands": [{ "command": command, "title": "Hello" }],
                "keybindings": [{ "command": command, "key": "ctrl+alt+h" }]
            }
        });
        std::fs::write(
            dir.join("extension.json"),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.join("guest.wat"), "(module)").unwrap();
    }

    #[test]
    fn legacy_state_file_defaults_missing_sections_and_preserves_disabled() {
        let root = temp_root("legacy-state");
        std::fs::write(
            root.join("state.json"),
            r#"{"disabled":["testpub.demo"]}"#,
        )
        .unwrap();
        let package = root.join("marketplace").join("demo");
        write_package(&package, "demo", "1.0.0", "demo.hello");
        let mut registry = ExtensionRegistry::new(root.clone());
        registry.install(&package, true, false).unwrap();
        assert!(!registry.get("testpub.demo").unwrap().enabled);

        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("state.json")).unwrap()).unwrap();
        assert_eq!(saved["disabled"][0], "testpub.demo");
        assert!(saved["configuration"].is_object());
        assert!(saved["dev_links"].is_object());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn marketplace_install_update_disable_and_uninstall() {
        let root = temp_root("lifecycle");
        let marketplace = root.join("marketplace");
        let package = marketplace.join("demo");
        write_package(&package, "demo", "0.1.0", "demo.hello");
        let mut registry = ExtensionRegistry::new(root.clone());
        registry.load();

        let scan = registry.scan_marketplace(&[]);
        assert_eq!(scan.entries.len(), 1, "{:?}", scan.errors);
        assert_eq!(scan.entries[0].capabilities, vec![Capability::WorkspaceRead]);

        let message = registry.install(&package, true, false).unwrap();
        assert!(message.contains("0.1.0"));
        let id = "testpub.demo";
        let ext = registry.get(id).expect("installed");
        assert!(ext.enabled);
        assert!(ext.path.starts_with(root.join("installed")));
        assert!(ext.path.join("guest.wat").is_file());

        registry.set_enabled(id, false).unwrap();
        assert!(!registry.get(id).unwrap().enabled);
        assert!(registry.active_manifests(true).is_empty());
        registry.set_enabled(id, true).unwrap();

        write_package(&package, "demo", "0.2.0", "demo.hello");
        let scan = registry.scan_marketplace(&[]);
        assert!(registry.update_available(&scan.entries[0]));
        registry.install(&package, true, false).unwrap();
        assert_eq!(registry.get(id).unwrap().version(), "0.2.0");

        registry.uninstall(id).unwrap();
        assert!(registry.get(id).is_none());
        assert!(!root.join("installed").join(id).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn broken_update_rolls_back_to_previous_version_and_logs_failure() {
        let root = temp_root("rollback");
        let package = root.join("marketplace").join("demo");
        write_package(&package, "demo", "1.0.0", "demo.hello");
        let mut registry = ExtensionRegistry::new(root.join("data"));
        registry.install(&package, true, false).unwrap();
        let id = "testpub.demo";
        assert_eq!(registry.get(id).unwrap().version(), "1.0.0");

        write_package(&package, "demo", "2.0.0", "demo.hello");
        registry.fail_post_install_validation = true;
        let error = registry.install(&package, true, false).unwrap_err();
        assert!(error.contains("failed validation"), "{error}");
        assert!(error.contains("restored the previously installed version"), "{error}");
        assert_eq!(
            registry.get(id).unwrap().version(),
            "1.0.0",
            "previous version must stay active after a broken update"
        );
        let destination = root.join("data").join("installed").join(id);
        let loaded = load_manifest_from_dir(&destination).unwrap();
        assert_eq!(loaded.manifest.version, "1.0.0");
        assert!(
            !root
                .join("data")
                .join("installed")
                .read_dir()
                .unwrap()
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().starts_with(".old-")),
            "rollback must consume the backup directory"
        );
        let logs = registry.logs_for(id);
        assert!(logs.contains("failed validation"), "{logs}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unsigned_and_untrusted_packages_are_blocked_by_policy() {
        let root = temp_root("policy");
        let package = root.join("pkg");
        write_package(&package, "signed", "1.0.0", "signed.run");
        let (private, public, key_id) = super::super::signature::generate_identity().unwrap();
        let metadata =
            super::super::signature::sign_package_with_private(&package, &private).unwrap();
        assert_eq!(metadata.key_id, key_id);
        let mut registry = ExtensionRegistry::new(root.join("data"));

        let review = registry.review_package(&package).unwrap();
        assert!(!review.installable(false));
        assert!(!review.installable(true));
        assert!(matches!(review.signature, SignatureStatus::SignedUntrusted { .. }));
        let err = registry.install(&package, true, false).unwrap_err();
        assert!(err.contains("untrusted"), "{err}");

        registry.trust_key(&public, "Trusted Test").unwrap();
        registry.install(&package, false, false).unwrap();
        assert!(registry.get("testpub.signed").is_some());

        let unsigned = root.join("unsigned");
        write_package(&unsigned, "unsigned", "1.0.0", "unsigned.run");
        assert!(registry.install(&unsigned, false, false).is_err());
        registry.install(&unsigned, true, false).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn workspace_trust_strips_privileged_extensions() {
        let root = temp_root("trust");
        let package = root.join("pkg");
        write_package(&package, "demo", "1.0.0", "demo.hello");
        let mut registry = ExtensionRegistry::new(root.join("data"));
        registry.install(&package, true, false).unwrap();
        assert_eq!(registry.active_manifests(true).len(), 1);
        assert!(registry.active_manifests(false).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn configuration_values_follow_contributed_schema_and_reset() {
        let root = temp_root("config");
        let package = root.join("pkg");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            package.join("extension.json"),
            serde_json::to_vec(&serde_json::json!({
                "name": "configurable",
                "publisher": "testpub",
                "version": "1.0.0",
                "capabilities": ["ui"],
                "contributes": {
                    "configuration": {
                        "title": "Configurable",
                        "properties": {
                            "greeting": { "type": "string", "default": "hi" },
                            "limit": { "type": "integer", "default": 10, "minimum": 1, "maximum": 20 },
                            "mode": { "type": "string", "default": "a", "enum": ["a", "b"] },
                            "enabled": { "type": "boolean", "default": true }
                        }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let mut registry = ExtensionRegistry::new(root.join("data"));
        registry.install(&package, true, false).unwrap();
        let id = "testpub.configurable";
        let defaults = registry.configuration_values(id);
        assert_eq!(defaults.get("greeting"), Some(&serde_json::json!("hi")));
        assert_eq!(defaults.get("limit"), Some(&serde_json::json!(10)));

        registry
            .set_configuration_value(id, "greeting", serde_json::json!("hello"))
            .unwrap();
        registry
            .set_configuration_value(id, "limit", serde_json::json!(20))
            .unwrap();
        assert!(registry
            .set_configuration_value(id, "greeting", serde_json::json!(5))
            .unwrap_err()
            .contains("string"));
        assert!(registry
            .set_configuration_value(id, "limit", serde_json::json!(21))
            .unwrap_err()
            .contains("at most"));
        assert!(registry
            .set_configuration_value(id, "limit", serde_json::json!(2.5))
            .unwrap_err()
            .contains("integer"));
        assert!(registry
            .set_configuration_value(id, "mode", serde_json::json!("c"))
            .unwrap_err()
            .contains("allowed values"));
        assert!(registry
            .set_configuration_value(id, "missing", serde_json::json!(true))
            .unwrap_err()
            .contains("no setting"));
        assert_eq!(
            registry.configuration_values(id).get("greeting"),
            Some(&serde_json::json!("hello"))
        );

        // Values persist across registry restarts and reset back to defaults.
        let mut reloaded = ExtensionRegistry::new(root.join("data"));
        reloaded.load();
        assert_eq!(
            reloaded.configuration_values(id).get("greeting"),
            Some(&serde_json::json!("hello"))
        );
        reloaded.reset_configuration(id).unwrap();
        assert_eq!(
            reloaded.configuration_values(id).get("greeting"),
            Some(&serde_json::json!("hi"))
        );
        reloaded
            .set_configuration_value(id, "greeting", serde_json::json!("kept"))
            .unwrap();
        reloaded.uninstall(id).unwrap();
        reloaded.install(&package, true, false).unwrap();
        assert_eq!(
            reloaded.configuration_values(id).get("greeting"),
            Some(&serde_json::json!("hi"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dev_links_hot_reload_when_files_change() {
        let root = temp_root("dev");
        let package = root.join("devpkg");
        write_package(&package, "devdemo", "1.0.0", "dev.hello");
        let mut registry = ExtensionRegistry::new(root.join("data"));
        registry.link_dev(&package).unwrap();
        assert!(registry.get("testpub.devdemo").unwrap().dev);
        let mut reopened = ExtensionRegistry::new(root.join("data"));
        reopened.load();
        assert!(reopened.get("testpub.devdemo").unwrap().dev);
        assert_eq!(reopened.dev_links().len(), 1);
        // Bump mtime by writing after a short sleep-free timestamp trick.
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_package(&package, "devdemo", "1.0.1", "dev.hello");
        let changed = registry.dev_reload_if_changed();
        assert_eq!(changed, vec!["testpub.devdemo".to_string()]);
        assert_eq!(registry.get("testpub.devdemo").unwrap().version(), "1.0.1");
        registry.unlink_dev("testpub.devdemo").unwrap();
        assert!(registry.get("testpub.devdemo").is_none());
        let mut reopened = ExtensionRegistry::new(root.join("data"));
        reopened.load();
        assert!(reopened.dev_links().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
