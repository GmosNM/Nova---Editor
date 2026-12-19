use super::*;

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

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalCursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
}

impl TerminalCursorStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::Block => "Block",
            Self::Bar => "Bar",
            Self::Underline => "Underline",
        }
    }

    pub const ALL: [Self; 3] = [Self::Block, Self::Bar, Self::Underline];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalBellBehavior {
    #[default]
    Visual,
    Off,
    Audio,
}

impl TerminalBellBehavior {
    pub fn label(self) -> &'static str {
        match self {
            Self::Visual => "Visual flash",
            Self::Off => "Off",
            Self::Audio => "System beep",
        }
    }

    pub const ALL: [Self; 3] = [Self::Visual, Self::Off, Self::Audio];
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TerminalRightClick {
    #[default]
    ContextMenu,
    Paste,
}

impl TerminalRightClick {
    pub fn label(self) -> &'static str {
        match self {
            Self::ContextMenu => "Context menu",
            Self::Paste => "Paste",
        }
    }

    pub const ALL: [Self; 2] = [Self::ContextMenu, Self::Paste];
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct TerminalProfile {
    pub id: String,
    pub name: String,
    pub shell: TerminalShell,
    pub custom_command: String,
    pub args: String,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub icon: String,
    pub color: String,
    pub remote: bool,
}

impl TerminalProfile {
    pub fn display_name(&self) -> &str {
        if self.name.trim().is_empty() {
            self.id.as_str()
        } else {
            self.name.as_str()
        }
    }

    pub fn command_line_with(&self, fallback: &TerminalConfig) -> String {
        let base = match self.shell {
            TerminalShell::PowerShell => "powershell.exe -NoLogo".to_owned(),
            TerminalShell::Pwsh => "pwsh.exe -NoLogo".to_owned(),
            TerminalShell::Cmd => "cmd.exe".to_owned(),
            TerminalShell::Bash => "bash.exe -i".to_owned(),
            TerminalShell::Wsl => "wsl.exe".to_owned(),
            TerminalShell::Custom => {
                let custom = self.custom_command.trim();
                if custom.is_empty() {
                    fallback.command_line()
                } else {
                    custom.to_owned()
                }
            }
        };
        let args = self.args.trim();
        if args.is_empty() {
            base
        } else {
            format!("{base} {args}")
        }
    }

    pub fn uses_remote_filesystem(&self) -> bool {
        self.remote || self.shell == TerminalShell::Wsl
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TerminalConfig {
    pub shell: TerminalShell,
    pub custom_command: String,
    pub profiles: Vec<TerminalProfile>,
    pub default_profile: String,
    pub scrollback: usize,
    pub font_size: f32,
    pub cursor_style: TerminalCursorStyle,
    pub bell_behavior: TerminalBellBehavior,
    pub copy_on_select: bool,
    pub right_click: TerminalRightClick,
    pub multiline_paste_confirm: bool,
    pub shell_integration: bool,
    pub wsl_mount_root: String,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            shell: TerminalShell::PowerShell,
            custom_command: String::new(),
            profiles: Vec::new(),
            default_profile: String::new(),
            scrollback: 2000,
            font_size: 13.0,
            cursor_style: TerminalCursorStyle::Block,
            bell_behavior: TerminalBellBehavior::Visual,
            copy_on_select: false,
            right_click: TerminalRightClick::ContextMenu,
            multiline_paste_confirm: true,
            shell_integration: true,
            wsl_mount_root: String::new(),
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

    pub fn effective_profiles(&self) -> Vec<TerminalProfile> {
        if !self.profiles.is_empty() {
            return self.profiles.clone();
        }
        vec![TerminalProfile {
            id: "default".to_owned(),
            name: self.shell.label().to_owned(),
            shell: self.shell,
            custom_command: self.custom_command.clone(),
            ..TerminalProfile::default()
        }]
    }

    pub fn active_profile(&self, requested: Option<&str>) -> TerminalProfile {
        let profiles = self.effective_profiles();
        let wanted = requested.unwrap_or(self.default_profile.trim());
        if !wanted.is_empty()
            && let Some(profile) = profiles
                .iter()
                .find(|profile| profile.id.eq_ignore_ascii_case(wanted))
        {
            return profile.clone();
        }
        profiles.first().cloned().unwrap_or_else(|| TerminalProfile {
            id: "default".to_owned(),
            name: self.shell.label().to_owned(),
            shell: self.shell,
            custom_command: self.custom_command.clone(),
            ..TerminalProfile::default()
        })
    }

    pub fn scrollback_range_valid(&self) -> bool {
        (500..=200_000).contains(&self.scrollback)
    }

    pub fn font_size_range_valid(&self) -> bool {
        (6.0..=48.0).contains(&self.font_size)
    }

    pub fn validate_profiles(&self) -> Result<(), String> {
        let mut ids = Vec::new();
        for profile in &self.profiles {
            let id = profile.id.trim();
            if id.is_empty() {
                return Err("Terminal profiles need an id".into());
            }
            if ids.iter().any(|existing: &String| existing.eq_ignore_ascii_case(id)) {
                return Err(format!("Duplicate terminal profile id: {id}"));
            }
            if profile.name.trim().is_empty() {
                return Err(format!("Terminal profile {id} needs a name"));
            }
            ids.push(id.to_owned());
        }
        let default = self.default_profile.trim();
        if !default.is_empty()
            && !self.profiles.is_empty()
            && !ids.iter().any(|id| id.eq_ignore_ascii_case(default))
        {
            return Err(format!("Default terminal profile not found: {default}"));
        }
        if !self.scrollback_range_valid() {
            return Err("Terminal scrollback must be between 500 and 200000 lines".into());
        }
        if !self.font_size_range_valid() {
            return Err("Terminal font size must be between 6 and 48".into());
        }
        Ok(())
    }
}
