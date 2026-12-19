use super::*;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct WorkspaceAiOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<AiProvider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_endpoint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redact_secrets: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_opt_in: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_completion: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded_paths: Option<String>,
}

impl WorkspaceAiOverrides {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn overlay(&mut self, higher: &WorkspaceAiOverrides) {
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(if higher.$field.is_some() {
                    self.$field = higher.$field.clone();
                })*
            };
        }
        take!(
            provider,
            endpoint,
            local_endpoint,
            model,
            local_model,
            temperature,
            context_tokens,
            max_tokens,
            local_only,
            redact_secrets,
            memory_opt_in,
            inline_completion,
            excluded_paths
        );
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct WorkspaceSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub word_wrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indent_size: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_on_save: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_on_type: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_on_paste: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostics_ignored: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inlay_hints: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemeChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breadcrumbs: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indent_guides: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sticky_scroll: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explorer_show_hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explorer_include: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explorer_exclude: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_include: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_exclude: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_nesting: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_icons: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsp_type_checking_mode: Option<TypeCheckingMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsp_extra_paths: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsp_server_settings: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<WorkspaceAiOverrides>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<TaskDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub run_configurations: Vec<RunConfiguration>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub launch_configurations: Vec<crate::debug::LaunchConfiguration>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_suites: Vec<crate::testing::TestSuiteConfig>,
}

fn merge_json_objects(base: &mut serde_json::Map<String, serde_json::Value>, overlay: &serde_json::Map<String, serde_json::Value>) {
    for (key, value) in overlay {
        match (base.get_mut(key), value) {
            (Some(serde_json::Value::Object(base_object)), serde_json::Value::Object(overlay_object)) => {
                merge_json_objects(base_object, overlay_object);
            }
            _ => {
                base.insert(key.clone(), value.clone());
            }
        }
    }
}

impl WorkspaceSettings {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Layers `higher` over `self`; unset fields inherit from the lower layer.
    pub fn overlay(&mut self, higher: &WorkspaceSettings) {
        macro_rules! take {
            ($($field:ident),* $(,)?) => {
                $(if higher.$field.is_some() {
                    self.$field = higher.$field.clone();
                })*
            };
        }
        take!(
            font_size,
            word_wrap,
            indent_size,
            format_on_save,
            format_on_type,
            format_on_paste,
            diagnostics_ignored,
            inlay_hints,
            theme,
            breadcrumbs,
            indent_guides,
            minimap,
            sticky_scroll,
            explorer_show_hidden,
            explorer_include,
            explorer_exclude,
            search_include,
            search_exclude,
            file_nesting,
            custom_icons,
            lsp_type_checking_mode,
            lsp_extra_paths
        );
        if let Some(higher_ai) = &higher.ai {
            let lower_ai = self.ai.get_or_insert_with(WorkspaceAiOverrides::default);
            lower_ai.overlay(higher_ai);
        }
        if let Some(overlay) = higher.lsp_server_settings.as_deref() {
            let merged = match (self.lsp_server_settings.as_deref(), overlay.trim()) {
                (_, "") => self.lsp_server_settings.clone(),
                (lower, upper) => {
                    let mut merged = lower
                        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
                        .and_then(|value| value.as_object().cloned())
                        .unwrap_or_default();
                    if let Ok(serde_json::Value::Object(upper)) =
                        serde_json::from_str::<serde_json::Value>(upper)
                    {
                        merge_json_objects(&mut merged, &upper);
                        serde_json::to_string(&merged).ok()
                    } else {
                        Some(upper.to_owned())
                    }
                }
            };
            self.lsp_server_settings = merged;
        }
        if !higher.tasks.is_empty() {
            for task in &higher.tasks {
                if let Some(existing) = self
                    .tasks
                    .iter_mut()
                    .find(|candidate| candidate.name.eq_ignore_ascii_case(&task.name))
                {
                    *existing = task.clone();
                } else {
                    self.tasks.push(task.clone());
                }
            }
        }
        if !higher.run_configurations.is_empty() {
            for configuration in &higher.run_configurations {
                if let Some(existing) = self
                    .run_configurations
                    .iter_mut()
                    .find(|candidate| candidate.name.eq_ignore_ascii_case(&configuration.name))
                {
                    *existing = configuration.clone();
                } else {
                    self.run_configurations.push(configuration.clone());
                }
            }
        }
        if !higher.launch_configurations.is_empty() {
            for configuration in &higher.launch_configurations {
                if let Some(existing) = self
                    .launch_configurations
                    .iter_mut()
                    .find(|candidate| candidate.name.eq_ignore_ascii_case(&configuration.name))
                {
                    *existing = configuration.clone();
                } else {
                    self.launch_configurations.push(configuration.clone());
                }
            }
        }
        if !higher.test_suites.is_empty() {
            for suite in &higher.test_suites {
                if let Some(existing) = self
                    .test_suites
                    .iter_mut()
                    .find(|candidate| candidate.name.eq_ignore_ascii_case(&suite.name))
                {
                    *existing = suite.clone();
                } else {
                    self.test_suites.push(suite.clone());
                }
            }
        }
    }

    pub fn apply_to(&self, base: &EditorConfig) -> EditorConfig {
        let mut config = base.clone();
        if let Some(font_size) = self.font_size {
            config.font_size = font_size;
        }
        if let Some(word_wrap) = self.word_wrap {
            config.word_wrap = word_wrap;
        }
        if let Some(indent_size) = self.indent_size {
            config.indent_size = indent_size;
        }
        if let Some(format_on_save) = self.format_on_save {
            config.format_on_save = format_on_save;
        }
        if let Some(format_on_type) = self.format_on_type {
            config.lsp.format_on_type = format_on_type;
        }
        if let Some(format_on_paste) = self.format_on_paste {
            config.lsp.format_on_paste = format_on_paste;
        }
        if let Some(ignored) = &self.diagnostics_ignored {
            for rule in ignored {
                if !config
                    .lsp
                    .diagnostics_ignored
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(rule))
                {
                    config.lsp.diagnostics_ignored.push(rule.clone());
                }
            }
        }
        if let Some(inlay_hints) = self.inlay_hints {
            config.inlay_hints = inlay_hints;
        }
        if let Some(theme) = self.theme {
            config.theme = theme;
        }
        if let Some(value) = self.breadcrumbs {
            config.breadcrumbs = value;
        }
        if let Some(value) = self.indent_guides {
            config.indent_guides = value;
        }
        if let Some(value) = self.minimap {
            config.minimap = value;
        }
        if let Some(value) = self.sticky_scroll {
            config.sticky_scroll = value;
        }
        if let Some(value) = self.explorer_show_hidden {
            config.explorer_show_hidden = value;
        }
        if let Some(value) = &self.explorer_include {
            config.explorer_include = value.clone();
        }
        if let Some(value) = &self.explorer_exclude {
            config.explorer_exclude = value.clone();
        }
        if let Some(value) = &self.search_include {
            config.search_include = value.clone();
        }
        if let Some(value) = &self.search_exclude {
            config.search_exclude = value.clone();
        }
        if let Some(value) = &self.file_nesting {
            config.file_nesting = value.clone();
        }
        if let Some(value) = &self.custom_icons {
            config.custom_icons = value.clone();
        }
        if let Some(mode) = self.lsp_type_checking_mode {
            config.lsp.type_checking_mode = mode;
        }
        if let Some(extra_paths) = &self.lsp_extra_paths {
            config.lsp.extra_paths = extra_paths.clone();
        }
        if let Some(overrides) = &self.ai {
            if let Some(provider) = overrides.provider {
                config.ai.set_provider(provider);
            }
            if let Some(value) = &overrides.endpoint {
                config.ai.endpoint = value.clone();
            }
            if let Some(value) = &overrides.local_endpoint {
                config.ai.local_endpoint = value.clone();
            }
            if let Some(value) = &overrides.model {
                config.ai.model = value.clone();
            }
            if let Some(value) = &overrides.local_model {
                config.ai.local_model = value.clone();
            }
            if let Some(value) = overrides.temperature {
                config.ai.temperature = value;
            }
            if let Some(value) = overrides.context_tokens {
                config.ai.context_tokens = value;
            }
            if let Some(value) = overrides.max_tokens {
                config.ai.max_tokens = value;
            }
            if let Some(value) = overrides.local_only {
                config.ai.local_only = value;
            }
            if let Some(value) = overrides.redact_secrets {
                config.ai.redact_secrets = value;
            }
            if let Some(value) = overrides.memory_opt_in {
                config.ai.memory_opt_in = value;
            }
            if let Some(value) = overrides.inline_completion {
                config.ai.inline_completion = value;
            }
            if let Some(value) = &overrides.excluded_paths {
                config.ai.excluded_paths = value.clone();
            }
        }
        if let Some(server_settings) = self.lsp_server_settings.as_deref() {
            let trimmed = server_settings.trim();
            if !trimmed.is_empty()
                && let Ok(serde_json::Value::Object(overlay)) =
                    serde_json::from_str::<serde_json::Value>(trimmed)
            {
                let mut merged = serde_json::from_str::<serde_json::Value>(
                    config.lsp.server_settings.trim(),
                )
                .ok()
                .and_then(|value| value.as_object().cloned())
                .unwrap_or_default();
                merge_json_objects(&mut merged, &overlay);
                if let Ok(serialized) = serde_json::to_string(&merged) {
                    config.lsp.server_settings = serialized;
                }
            }
        }
        config
    }
}

pub fn workspace_settings_path(root: &Path) -> PathBuf {
    root.join(".nova").join("settings.json")
}

pub fn load_workspace_settings(root: &Path) -> Result<Option<WorkspaceSettings>, String> {
    let path = workspace_settings_path(root);
    match std::fs::read(&path) {
        Ok(contents) => serde_json::from_slice(&contents)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

static NEXT_SETTINGS_TEMP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn save_workspace_settings(root: &Path, settings: &WorkspaceSettings) -> Result<(), String> {
    let path = workspace_settings_path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let contents = serde_json::to_vec_pretty(settings)
        .map_err(|error| format!("Could not serialize workspace settings: {error}"))?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary_path = None;
    let mut temporary_file = None;
    for _ in 0..10 {
        let candidate = parent.join(format!(
            ".settings-{}-{}-{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default(),
            NEXT_SETTINGS_TEMP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                temporary_path = Some(candidate);
                temporary_file = Some(file);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", candidate.display())),
        }
    }
    let temporary_path = temporary_path
        .ok_or_else(|| format!("{}: could not allocate a temporary file", path.display()))?;
    let mut temporary_file = temporary_file
        .ok_or_else(|| format!("{}: temporary file was not opened", path.display()))?;
    let write_result = {
        use std::io::Write;
        temporary_file
            .write_all(&contents)
            .and_then(|()| temporary_file.sync_all())
    };
    drop(temporary_file);
    let result = write_result
        .map_err(|error| format!("{}: {error}", temporary_path.display()))
        .and_then(|()| {
            std::fs::rename(&temporary_path, &path)
                .map_err(|error| format!("{}: {error}", path.display()))
        });
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temporary_path);
        return Err(error);
    }
    Ok(())
}
