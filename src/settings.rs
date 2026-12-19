use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    HighContrast,
}

impl ThemeChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::HighContrast => "High contrast",
        }
    }

    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::HighContrast];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RenderWhitespace {
    #[default]
    None,
    Selection,
    All,
}

impl RenderWhitespace {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Never",
            Self::Selection => "In selection",
            Self::All => "Always",
        }
    }

    pub const ALL: [Self; 3] = [Self::None, Self::Selection, Self::All];
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ThemeOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gutter: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyword: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub string: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

impl ThemeOverrides {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn color(input: &Option<String>) -> Option<eframe::egui::Color32> {
        input.as_deref().and_then(parse_hex_color)
    }
}

pub fn parse_hex_color(input: &str) -> Option<eframe::egui::Color32> {
    use eframe::egui::Color32;
    let hex = input.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            let value = u32::from_str_radix(hex, 16).ok()?;
            Some(Color32::from_rgb(
                ((value >> 16) & 0xff) as u8,
                ((value >> 8) & 0xff) as u8,
                (value & 0xff) as u8,
            ))
        }
        8 => {
            let value = u32::from_str_radix(hex, 16).ok()?;
            Some(Color32::from_rgba_unmultiplied(
                ((value >> 24) & 0xff) as u8,
                ((value >> 16) & 0xff) as u8,
                ((value >> 8) & 0xff) as u8,
                (value & 0xff) as u8,
            ))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandScope {
    #[default]
    Global,
    Editor,
    TextInput,
}

impl CommandScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::Editor => "Editor focused",
            Self::TextInput => "Text field focused",
        }
    }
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
    #[serde(default)]
    pub custom: BTreeMap<String, String>,
    #[serde(default)]
    pub scopes: BTreeMap<String, CommandScope>,
}

impl Keybindings {
    fn legacy_binding_mut(&mut self, id: &str) -> Option<&mut String> {
        Some(match id {
            "command_palette" => &mut self.command_palette,
            "project_run" => &mut self.project_run,
            "project_test" => &mut self.project_test,
            "quick_open" => &mut self.quick_open,
            "find_in_files" => &mut self.find_in_files,
            "search" => &mut self.search,
            "save" => &mut self.save,
            "save_as" => &mut self.save_as,
            "markdown_preview" => &mut self.markdown_preview,
            "split_editor" => &mut self.split_editor,
            "open_file" => &mut self.open_file,
            "new_tab" => &mut self.new_tab,
            "close_tab" => &mut self.close_tab,
            "next_tab" => &mut self.next_tab,
            "open_workspace" => &mut self.open_workspace,
            "terminal" => &mut self.terminal,
            "undo" => &mut self.undo,
            "redo" => &mut self.redo,
            "completion" => &mut self.completion,
            "hover" => &mut self.hover,
            "definition" => &mut self.definition,
            "signature_help" => &mut self.signature_help,
            "rename_symbol" => &mut self.rename_symbol,
            "find_references" => &mut self.find_references,
            "goto_line" => &mut self.goto_line,
            "format_document" => &mut self.format_document,
            "quick_fix" => &mut self.quick_fix,
            "toggle_wrap" => &mut self.toggle_wrap,
            "toggle_comment" => &mut self.toggle_comment,
            _ => return None,
        })
    }

    pub fn binding_for(&self, id: &str) -> Option<String> {
        if let Some(binding) = self.custom.get(id) {
            return Some(binding.clone());
        }
        let mut copy = self.clone();
        copy.legacy_binding_mut(id).map(|binding| binding.clone())
    }

    pub fn set_binding(&mut self, id: &str, binding: &str) {
        let binding = binding.trim();
        if let Some(legacy) = self.legacy_binding_mut(id) {
            *legacy = binding.to_owned();
            self.custom.remove(id);
        } else {
            self.custom.insert(id.to_owned(), binding.to_owned());
        }
    }

    pub fn reset_binding(&mut self, id: &str) {
        self.custom.remove(id);
        let defaults = Self::default();
        if let Some(legacy) = self.legacy_binding_mut(id) {
            if let Some(default_value) = defaults.binding_for(id) {
                *legacy = default_value;
            }
        }
    }

    pub fn reset_all(&mut self) {
        *self = Self::default();
    }

    pub fn conflicts(&self, ids: &[(&str, &str)]) -> Vec<(String, Vec<String>)> {
        let mut by_binding: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, fallback) in ids {
            let binding = self
                .binding_for(id)
                .unwrap_or_else(|| (*fallback).to_owned());
            if binding.trim().is_empty() {
                continue;
            }
            by_binding
                .entry(normalize_binding(&binding))
                .or_default()
                .push((*id).to_owned());
        }
        by_binding
            .into_iter()
            .filter(|(_, commands)| commands.len() > 1)
            .map(|(binding, commands)| (binding, commands))
            .collect()
    }
}

pub fn normalize_binding(binding: &str) -> String {
    binding
        .split_whitespace()
        .filter_map(|step| {
            let parts: Vec<String> = step
                .split('+')
                .map(|part| part.trim().to_ascii_lowercase())
                .filter(|part| !part.is_empty())
                .collect();
            if parts.is_empty() {
                return None;
            }
            let (key, modifiers) = parts.split_last().expect("non-empty binding");
            let mut canonical: Vec<&str> = Vec::new();
            for modifier in modifiers {
                let canonical_modifier = match modifier.as_str() {
                    "ctrl" | "control" => "ctrl",
                    "shift" => "shift",
                    "alt" => "alt",
                    "cmd" | "command" | "super" => "cmd",
                    other => other,
                };
                if !canonical.contains(&canonical_modifier) {
                    canonical.push(canonical_modifier);
                }
            }
            canonical.sort_unstable();
            canonical.push(key);
            Some(canonical.join("+"))
        })
        .collect::<Vec<_>>()
        .join(" ")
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
            custom: BTreeMap::new(),
            scopes: BTreeMap::new(),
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
    pub format_on_type: bool,
    pub format_on_paste: bool,
    pub diagnostics_ignored: Vec<String>,
    pub approved_server_installs: Vec<String>,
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
    #[serde(default)]
    pub render_whitespace: RenderWhitespace,
    #[serde(default)]
    pub render_line_endings: bool,
    #[serde(default)]
    pub rulers: String,
    #[serde(default)]
    pub explorer_show_hidden: bool,
    #[serde(default)]
    pub explorer_include: String,
    #[serde(default)]
    pub explorer_exclude: String,
    #[serde(default = "default_file_nesting")]
    pub file_nesting: String,
    #[serde(default)]
    pub custom_icons: String,
    #[serde(default)]
    pub search_include: String,
    #[serde(default)]
    pub search_exclude: String,
    #[serde(default)]
    pub rainbow_brackets: bool,
    #[serde(default)]
    pub highlight_current_scope: bool,
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    #[serde(default = "default_font_fallbacks")]
    pub font_fallbacks: String,
    #[serde(default = "default_true")]
    pub font_ligatures: bool,
    #[serde(default)]
    pub language_font_sizes: BTreeMap<String, f32>,
    #[serde(default = "default_large_file_mode_mb")]
    pub large_file_mode_mb: u64,
    #[serde(default = "default_true")]
    pub watch_external_files: bool,
    #[serde(default = "default_true")]
    pub auto_reload_external: bool,
    #[serde(default = "default_true")]
    pub backup_history: bool,
    #[serde(default = "default_backup_limit")]
    pub backup_limit: usize,
    #[serde(default = "default_chord_timeout_ms")]
    pub chord_timeout_ms: u64,
    #[serde(default)]
    pub theme_overrides: ThemeOverrides,
    #[serde(default)]
    pub settings_version: u32,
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

fn default_line_height() -> f32 {
    1.3125
}

fn default_font_fallbacks() -> String {
    "Cascadia Mono, Consolas, Segoe UI".to_owned()
}

fn default_file_nesting() -> String {
    "package.json -> package-lock.json, yarn.lock, pnpm-lock.yaml\n*.ts -> *.test.ts, *.spec.ts, *.d.ts\n*.tsx -> *.test.tsx, *.spec.tsx\n*.js -> *.test.js, *.spec.js\n*.py -> test_*.py, *_test.py".to_owned()
}

fn default_large_file_mode_mb() -> u64 {
    64
}

fn default_backup_limit() -> usize {
    20
}

fn default_chord_timeout_ms() -> u64 {
    1000
}

pub const CURRENT_SETTINGS_VERSION: u32 = 2;

impl EditorConfig {
    pub fn migrate(&mut self) -> bool {
        if self.settings_version >= CURRENT_SETTINGS_VERSION {
            return false;
        }
        if self.settings_version == 0 {
            if self.line_height <= 0.0 {
                self.line_height = default_line_height();
            }
            if self.backup_limit == 0 {
                self.backup_limit = default_backup_limit();
            }
            if self.chord_timeout_ms == 0 {
                self.chord_timeout_ms = default_chord_timeout_ms();
            }
            if self.font_fallbacks.trim().is_empty() {
                self.font_fallbacks = default_font_fallbacks();
            }
        }
        self.settings_version = CURRENT_SETTINGS_VERSION;
        true
    }

    pub fn ruler_columns(&self) -> Vec<usize> {
        self.rulers
            .split(|ch: char| matches!(ch, ',' | ' ' | ';'))
            .filter_map(|part| part.trim().parse::<usize>().ok())
            .filter(|column| *column > 0)
            .collect()
    }

    pub fn font_size_for_path(&self, path: Option<&Path>) -> f32 {
        let Some(extension) = path
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str())
        else {
            return self.font_size;
        };
        self.language_font_sizes
            .get(&extension.to_ascii_lowercase())
            .or_else(|| self.language_font_sizes.get(extension))
            .copied()
            .filter(|size| *size >= 6.0 && *size <= 96.0)
            .unwrap_or(self.font_size)
    }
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
            render_whitespace: RenderWhitespace::None,
            render_line_endings: false,
            rulers: String::new(),
            explorer_show_hidden: false,
            explorer_include: String::new(),
            explorer_exclude: String::new(),
            file_nesting: default_file_nesting(),
            custom_icons: String::new(),
            search_include: String::new(),
            search_exclude: String::new(),
            rainbow_brackets: false,
            highlight_current_scope: false,
            line_height: default_line_height(),
            font_fallbacks: default_font_fallbacks(),
            font_ligatures: true,
            language_font_sizes: BTreeMap::new(),
            large_file_mode_mb: default_large_file_mode_mb(),
            watch_external_files: true,
            auto_reload_external: true,
            backup_history: true,
            backup_limit: default_backup_limit(),
            chord_timeout_ms: default_chord_timeout_ms(),
            theme_overrides: ThemeOverrides::default(),
            settings_version: CURRENT_SETTINGS_VERSION,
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
    #[serde(default)]
    pub split: Option<SessionSplit>,
    #[serde(default)]
    pub terminal_open: bool,
    #[serde(default)]
    pub terminal_cwd: Option<PathBuf>,
    #[serde(default)]
    pub terminal_shell: Option<TerminalShell>,
    #[serde(default)]
    pub terminal_height: Option<f32>,
    #[serde(default)]
    pub workspace_file: Option<PathBuf>,
    #[serde(default)]
    pub workspace_tabs: Vec<Vec<PathBuf>>,
    #[serde(default)]
    pub active_workspace_tab: usize,
    #[serde(default)]
    pub pinned_workspaces: Vec<PathBuf>,
    #[serde(default)]
    pub trusted_workspaces: Vec<PathBuf>,
    #[serde(default)]
    pub bookmarks: Vec<SessionBookmark>,
    #[serde(default)]
    pub search_queries: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionBookmark {
    #[serde(default)]
    pub path: Option<PathBuf>,
    pub row: usize,
    pub col: usize,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub temporary: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SessionSplit {
    #[serde(default)]
    pub left_document: Option<usize>,
    #[serde(default)]
    pub right_document: Option<usize>,
    #[serde(default)]
    pub active_left: bool,
    #[serde(default)]
    pub vertical: bool,
    #[serde(default)]
    pub minimized: Option<bool>,
    #[serde(default)]
    pub maximized: Option<bool>,
    #[serde(default)]
    pub minimized_left: Option<bool>,
    #[serde(default)]
    pub minimized_right: Option<bool>,
    #[serde(default)]
    pub maximized_left: Option<bool>,
    #[serde(default)]
    pub maximized_right: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionDocument {
    pub path: Option<PathBuf>,
    pub scratch: Option<PathBuf>,
    pub row: usize,
    pub col: usize,
    pub scroll_row: usize,
    pub scroll_col: usize,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub group: u8,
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
