use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct EditorConfig {
    pub font_size: f32,
    pub theme: ThemeChoice,
    pub word_wrap: bool,
    pub indent_size: usize,
    pub vim_mode: bool,
    pub onboarding_complete: bool,
    pub autosave: bool,
    pub autosave_interval_secs: u64,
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
            vim_mode: true,
            onboarding_complete: false,
            autosave: true,
            autosave_interval_secs: 30,
            keys: Keybindings::default(),
            ai: AiConfig::default(),
            python: PythonConfig::default(),
            lsp: LspConfig::default(),
            terminal: TerminalConfig::default(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionState {
    pub workspace: Option<PathBuf>,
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
