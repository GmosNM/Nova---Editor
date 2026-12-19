use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiProvider {
    #[default]
    GitHubCopilot,
    Qoder,
    CustomCommand,
}

impl AiProvider {
    pub fn label(self) -> &'static str {
        match self {
            Self::GitHubCopilot => "GitHub Copilot",
            Self::Qoder => "Qoder",
            Self::CustomCommand => "Custom command",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub command: String,
    pub arguments: String,
    pub build_command: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: AiProvider::GitHubCopilot,
            command: "copilot".to_owned(),
            arguments: "-p".to_owned(),
            build_command: String::new(),
        }
    }
}

impl AiConfig {
    fn provider_defaults(provider: AiProvider) -> Option<(&'static str, &'static str)> {
        match provider {
            AiProvider::GitHubCopilot => Some(("copilot", "-p")),
            AiProvider::Qoder => Some(("qoder", "-p")),
            AiProvider::CustomCommand => None,
        }
    }

    pub fn set_provider(&mut self, provider: AiProvider) {
        let previous = self.provider;
        if previous == provider {
            return;
        }
        if let (Some((old_command, old_arguments)), Some((command, arguments))) = (
            Self::provider_defaults(previous),
            Self::provider_defaults(provider),
        ) && self.command.trim() == old_command
            && self.arguments.trim() == old_arguments
        {
            self.command = command.to_owned();
            self.arguments = arguments.to_owned();
        }
        self.provider = provider;
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AiChatMessage {
    pub role: AiChatRole,
    pub content: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiChatRole {
    User,
    Assistant,
    Thinking,
    Output,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Keybindings {
    pub command_palette: String,
    pub project_run: String,
    pub project_test: String,
    pub quick_open: String,
    pub find_in_files: String,
    pub search: String,
    pub save: String,
    pub save_as: String,
    pub markdown_preview: String,
    pub split_editor: String,
    pub open_file: String,
    pub new_tab: String,
    pub close_tab: String,
    pub next_tab: String,
    pub open_workspace: String,
    pub terminal: String,
    pub undo: String,
    pub redo: String,
    pub completion: String,
    pub hover: String,
    pub definition: String,
    pub signature_help: String,
    pub rename_symbol: String,
    pub find_references: String,
    pub goto_line: String,
    pub format_document: String,
    pub quick_fix: String,
    pub toggle_wrap: String,
    pub toggle_comment: String,
}

impl Default for Keybindings {
    fn default() -> Self {
        Self {
            command_palette: "Ctrl+Shift+P".to_owned(),
            project_run: "Ctrl+Shift+R".to_owned(),
            project_test: "Ctrl+Shift+T".to_owned(),
            quick_open: "Ctrl+P".to_owned(),
            find_in_files: "Ctrl+Shift+F".to_owned(),
            search: "Ctrl+F".to_owned(),
            save: "Ctrl+S".to_owned(),
            save_as: "Ctrl+Shift+S".to_owned(),
            markdown_preview: "Ctrl+Shift+V".to_owned(),
            split_editor: "Ctrl+\\".to_owned(),
            open_file: "Ctrl+O".to_owned(),
            new_tab: "Ctrl+N".to_owned(),
            close_tab: "Ctrl+W".to_owned(),
            next_tab: "Ctrl+Tab".to_owned(),
            open_workspace: "Ctrl+Shift+O".to_owned(),
            terminal: "Ctrl+`".to_owned(),
            undo: "Ctrl+Z".to_owned(),
            redo: "Ctrl+Y".to_owned(),
            completion: "Ctrl+Space".to_owned(),
            hover: "Ctrl+K".to_owned(),
            definition: "F12".to_owned(),
            signature_help: "Ctrl+Shift+Space".to_owned(),
            rename_symbol: "F2".to_owned(),
            find_references: "Shift+F12".to_owned(),
            goto_line: "Ctrl+G".to_owned(),
            format_document: "Alt+Shift+F".to_owned(),
            quick_fix: "Ctrl+.".to_owned(),
            toggle_wrap: "Alt+Z".to_owned(),
            toggle_comment: "Ctrl+/".to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalShell {
    #[default]
    PowerShell,
    Pwsh,
    Cmd,
    Bash,
    Wsl,
    Custom,
}

impl TerminalShell {
    pub fn label(self) -> &'static str {
        match self {
            Self::PowerShell => "Windows PowerShell",
            Self::Pwsh => "PowerShell 7",
            Self::Cmd => "Command Prompt",
            Self::Bash => "Git Bash",
            Self::Wsl => "WSL",
            Self::Custom => "Custom shell",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::Pwsh => "PowerShell 7",
            Self::Cmd => "Command Prompt",
            Self::Bash => "Git Bash",
            Self::Wsl => "WSL",
            Self::Custom => "Shell",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct TerminalConfig {
    pub shell: TerminalShell,
    pub custom_command: String,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            shell: TerminalShell::PowerShell,
            custom_command: String::new(),
        }
    }
}

impl TerminalConfig {
    pub fn command_line(&self) -> String {
        match self.shell {
            TerminalShell::PowerShell => "powershell.exe -NoLogo".to_owned(),
            TerminalShell::Pwsh => "pwsh.exe -NoLogo".to_owned(),
            TerminalShell::Cmd => "cmd.exe".to_owned(),
            TerminalShell::Bash => "bash.exe -i".to_owned(),
            TerminalShell::Wsl => "wsl.exe".to_owned(),
            TerminalShell::Custom => {
                let custom = self.custom_command.trim();
                if custom.is_empty() {
                    "powershell.exe -NoLogo".to_owned()
                } else {
                    custom.to_owned()
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct PythonConfig {
    pub interpreter: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TypeCheckingMode {
    #[default]
    ServerDefault,
    Off,
    Basic,
    Standard,
    Strict,
}

impl TypeCheckingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::ServerDefault => "Server default",
            Self::Off => "Off",
            Self::Basic => "Basic",
            Self::Standard => "Standard",
            Self::Strict => "Strict",
        }
    }

    pub fn server_value(self) -> Option<&'static str> {
        match self {
            Self::ServerDefault => None,
            Self::Off => Some("off"),
            Self::Basic => Some("basic"),
            Self::Standard => Some("standard"),
            Self::Strict => Some("strict"),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct LspConfig {
    pub type_checking_mode: TypeCheckingMode,
    pub extra_paths: String,
    pub server_settings: String,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CursorStyle {
    #[default]
    Block,
    Line,
    Underline,
}

impl CursorStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Block => "Block",
            Self::Line => "Line",
            Self::Underline => "Underline",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct EditorConfig {
    pub font_size: f32,
    pub theme: ThemeChoice,
    pub word_wrap: bool,
    pub indent_size: usize,
    pub format_on_save: bool,
    pub inlay_hints: bool,
    pub vim_mode: bool,
    pub onboarding_complete: bool,
    pub autosave: bool,
    pub autosave_interval_secs: u64,
    #[serde(default = "default_true")]
    pub breadcrumbs: bool,
    #[serde(default = "default_true")]
    pub indent_guides: bool,
    #[serde(default = "default_true")]
    pub minimap: bool,
    #[serde(default = "default_true")]
    pub sticky_scroll: bool,
    #[serde(default = "default_true")]
    pub smooth_scroll: bool,
    #[serde(default = "default_true")]
    pub smooth_caret: bool,
    #[serde(default = "default_true")]
    pub cursor_blink: bool,
    #[serde(default)]
    pub cursor_style: CursorStyle,
    #[serde(default)]
    pub reduced_motion: bool,
    pub keys: Keybindings,
    #[serde(default)]
    pub ai: AiConfig,
    #[serde(default)]
    pub python: PythonConfig,
    #[serde(default)]
    pub lsp: LspConfig,
    #[serde(default)]
    pub terminal: TerminalConfig,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            theme: ThemeChoice::Dark,
            word_wrap: false,
            indent_size: 4,
            format_on_save: true,
            inlay_hints: true,
            vim_mode: true,
            onboarding_complete: false,
            autosave: true,
            autosave_interval_secs: 30,
            breadcrumbs: true,
            indent_guides: true,
            minimap: true,
            sticky_scroll: true,
            smooth_scroll: true,
            smooth_caret: true,
            cursor_blink: true,
            cursor_style: CursorStyle::Block,
            reduced_motion: false,
            keys: Keybindings::default(),
            ai: AiConfig::default(),
            python: PythonConfig::default(),
            lsp: LspConfig::default(),
            terminal: TerminalConfig::default(),
        }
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
    pub inlay_hints: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsp_type_checking_mode: Option<TypeCheckingMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsp_extra_paths: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lsp_server_settings: Option<String>,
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
        if let Some(inlay_hints) = self.inlay_hints {
            config.inlay_hints = inlay_hints;
        }
        if let Some(mode) = self.lsp_type_checking_mode {
            config.lsp.type_checking_mode = mode;
        }
        if let Some(extra_paths) = &self.lsp_extra_paths {
            config.lsp.extra_paths = extra_paths.clone();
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

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionState {
    pub workspace: Option<PathBuf>,
    #[serde(default)]
    pub workspaces: Vec<PathBuf>,
    pub active_index: usize,
    pub documents: Vec<SessionDocument>,
    #[serde(default)]
    pub recent_files: Vec<PathBuf>,
    #[serde(default)]
    pub recent_workspaces: Vec<PathBuf>,
    #[serde(default)]
    pub chat_history: Vec<AiChatMessage>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionDocument {
    pub path: Option<PathBuf>,
    pub scratch: Option<PathBuf>,
    pub row: usize,
    pub col: usize,
    pub scroll_row: usize,
    pub scroll_col: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_missing_values_and_exposes_keybindings() {
        let config: EditorConfig =
            serde_json::from_str(r#"{"font_size":18.0,"keys":{"quick_open":"Ctrl+O"}}"#)
                .expect("deserialize partial config");

        assert_eq!(config.font_size, 18.0);
        assert_eq!(config.keys.quick_open, "Ctrl+O");
        assert_eq!(config.keys.find_in_files, "Ctrl+Shift+F");
        assert_eq!(config.keys.open_file, "Ctrl+O");
        assert_eq!(config.keys.open_workspace, "Ctrl+Shift+O");
        assert_eq!(config.keys.definition, "F12");
        assert!(config.autosave);
        assert!(config.vim_mode);
        assert_eq!(config.indent_size, 4);
        assert_eq!(config.keys.save_as, "Ctrl+Shift+S");
        assert_eq!(config.keys.markdown_preview, "Ctrl+Shift+V");
        assert_eq!(config.keys.split_editor, "Ctrl+\\");
        assert!(config.python.interpreter.is_empty());
        assert_eq!(
            config.lsp.type_checking_mode,
            TypeCheckingMode::ServerDefault
        );
        assert!(config.lsp.extra_paths.is_empty());
        assert!(config.lsp.server_settings.is_empty());
        assert_eq!(config.terminal, TerminalConfig::default());
    }

    #[test]
    fn python_interpreter_setting_round_trips() {
        let config: EditorConfig = serde_json::from_str(
            r#"{"python":{"interpreter":"C:\\workspace\\.venv\\Scripts\\python.exe"}}"#,
        )
        .expect("deserialize python config");
        assert_eq!(
            config.python.interpreter,
            r"C:\workspace\.venv\Scripts\python.exe"
        );

        let value = serde_json::to_value(&config).expect("serialize config");
        assert_eq!(
            value["python"]["interpreter"],
            json_string(r"C:\workspace\.venv\Scripts\python.exe")
        );
    }

    #[test]
    fn language_server_settings_round_trip() {
        let config: EditorConfig = serde_json::from_str(
            r#"{"lsp":{"type_checking_mode":"strict","extra_paths":"libs\nvendor","server_settings":"{\"rust-analyzer\":{\"checkOnSave\":true}}"}}"#,
        )
        .expect("deserialize language server config");
        assert_eq!(config.lsp.type_checking_mode, TypeCheckingMode::Strict);
        assert_eq!(config.lsp.extra_paths, "libs\nvendor");
        assert!(config.lsp.server_settings.contains("rust-analyzer"));
        assert_eq!(TypeCheckingMode::ServerDefault.server_value(), None);
        assert_eq!(TypeCheckingMode::Basic.server_value(), Some("basic"));
        assert_eq!(TypeCheckingMode::Strict.server_value(), Some("strict"));
    }

    #[test]
    fn terminal_shell_profile_round_trips() {
        let config: EditorConfig = serde_json::from_str(
            r#"{"terminal":{"shell":"pwsh","custom_command":"nu.exe --login"}}"#,
        )
        .expect("deserialize terminal config");
        assert_eq!(config.terminal.shell, TerminalShell::Pwsh);
        assert_eq!(config.terminal.command_line(), "pwsh.exe -NoLogo");
        let custom = TerminalConfig {
            shell: TerminalShell::Custom,
            custom_command: "bash.exe -i".to_owned(),
        };
        let value = serde_json::to_value(&custom).expect("serialize terminal config");
        assert_eq!(value["shell"], json_string("custom"));
        assert_eq!(value["custom_command"], json_string("bash.exe -i"));
    }

    fn json_string(value: &str) -> serde_json::Value {
        serde_json::Value::String(value.to_owned())
    }

    #[test]
    fn workspace_settings_skip_unset_fields_and_merge_server_json() {
        let root = std::env::temp_dir().join(format!(
            "nova-workspace-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let saved = WorkspaceSettings {
            font_size: Some(19.0),
            format_on_save: Some(false),
            inlay_hints: Some(false),
            lsp_type_checking_mode: Some(TypeCheckingMode::Strict),
            lsp_extra_paths: Some("libs\nvendor".to_owned()),
            lsp_server_settings: Some(
                r#"{"rust-analyzer":{"checkOnSave":false},"pyright":{"analysis":{"diagnosticMode":"workspace"}}}"#
                    .to_owned(),
            ),
            ..Default::default()
        };
        save_workspace_settings(&root, &saved).expect("save workspace settings");
        let raw = std::fs::read_to_string(workspace_settings_path(&root)).unwrap();
        assert!(raw.contains("font_size"));
        assert!(!raw.contains("word_wrap"));
        assert!(!raw.contains("indent_size"));
        let loaded = load_workspace_settings(&root)
            .expect("load workspace settings")
            .expect("settings file exists");
        assert_eq!(loaded, saved);
        assert!(!loaded.is_empty());

        let mut base = EditorConfig::default();
        base.lsp.server_settings =
            r#"{"rust-analyzer":{"checkOnSave":true,"diagnostics":false},"other":{"keep":1}}"#
                .to_owned();
        let applied = loaded.apply_to(&base);
        assert_eq!(applied.font_size, 19.0);
        assert_eq!(applied.word_wrap, base.word_wrap);
        assert_eq!(applied.indent_size, base.indent_size);
        assert!(!applied.format_on_save);
        assert!(!applied.inlay_hints);
        assert_eq!(applied.lsp.type_checking_mode, TypeCheckingMode::Strict);
        assert_eq!(applied.lsp.extra_paths, "libs\nvendor");
        let merged: serde_json::Value =
            serde_json::from_str(&applied.lsp.server_settings).unwrap();
        assert_eq!(merged["rust-analyzer"]["checkOnSave"], false);
        assert_eq!(merged["rust-analyzer"]["diagnostics"], false);
        assert_eq!(merged["other"]["keep"], 1);
        assert_eq!(
            merged["pyright"]["analysis"]["diagnosticMode"],
            "workspace"
        );
        save_workspace_settings(&root, &saved).expect("overwrite workspace settings");
        let entries: Vec<_> = std::fs::read_dir(root.join(".nova"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, ["settings.json"]);

        std::fs::write(workspace_settings_path(&root), "{not json").unwrap();
        assert!(load_workspace_settings(&root).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn switching_provider_updates_default_cli_but_preserves_custom_commands() {
        let mut config = AiConfig::default();
        config.set_provider(AiProvider::Qoder);
        assert_eq!(config.provider, AiProvider::Qoder);
        assert_eq!(config.command, "qoder");
        assert_eq!(config.arguments, "-p");

        config.command = "my-qoder".to_owned();
        config.set_provider(AiProvider::GitHubCopilot);
        assert_eq!(config.provider, AiProvider::GitHubCopilot);
        assert_eq!(config.command, "my-qoder");
        assert_eq!(config.arguments, "-p");

        config.set_provider(AiProvider::CustomCommand);
        assert_eq!(config.provider, AiProvider::CustomCommand);
        assert_eq!(config.command, "my-qoder");
    }
}
