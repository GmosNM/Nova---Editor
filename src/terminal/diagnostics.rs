use super::*;
use crate::settings::{TerminalConfig, TerminalShell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalDiagnosticLevel {
    Ok,
    Info,
    Warning,
    Error,
}

impl TerminalDiagnosticLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Info => "Info",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalDiagnostic {
    pub label: String,
    pub value: String,
    pub level: TerminalDiagnosticLevel,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalEnvironmentReport {
    pub profile_id: String,
    pub profile_name: String,
    pub shell_label: String,
    pub command_line: String,
    pub items: Vec<TerminalDiagnostic>,
}

fn command_program(command_line: &str) -> String {
    let trimmed = command_line.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").trim().to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix('\'') {
        return rest.split('\'').next().unwrap_or("").trim().to_owned();
    }
    trimmed.split_whitespace().next().unwrap_or("").to_owned()
}

pub(crate) fn resolve_program_in(
    program: &str,
    path_env: &str,
    pathext: &str,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    let program = program.trim().trim_matches('"');
    if program.is_empty() {
        return None;
    }
    let has_extension = Path::new(program).extension().is_some();
    let is_path = program.contains('\\') || program.contains('/') || program.contains(':');
    let mut bases = Vec::new();
    if is_path {
        let candidate = PathBuf::from(program);
        if candidate.is_absolute() {
            bases.push(candidate);
        } else if let Some(cwd) = cwd {
            bases.push(cwd.join(candidate));
        } else {
            bases.push(candidate);
        }
    } else {
        if let Some(cwd) = cwd {
            bases.push(cwd.join(program));
        }
        for directory in path_env
            .split(';')
            .map(str::trim)
            .map(|entry| entry.trim_matches('"'))
            .filter(|entry| !entry.is_empty())
        {
            bases.push(Path::new(directory).join(program));
        }
    }
    let mut extensions = Vec::new();
    if !has_extension {
        for extension in pathext
            .split(';')
            .map(str::trim)
            .filter(|extension| !extension.is_empty())
        {
            if extension.starts_with('.') {
                extensions.push(extension.to_owned());
            } else {
                extensions.push(format!(".{extension}"));
            }
        }
    }
    for base in bases {
        if base.is_file() {
            return Some(base);
        }
        for extension in &extensions {
            let mut candidate = base.as_os_str().to_os_string();
            candidate.push(extension);
            let candidate = PathBuf::from(candidate);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn resolve_program(program: &str, cwd: Option<&Path>) -> Option<PathBuf> {
    let path_env = std::env::var("PATH").unwrap_or_default();
    let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned());
    resolve_program_in(program, &path_env, &pathext, cwd)
}

fn integration_diagnostic(
    shell: TerminalShell,
    enabled: bool,
) -> TerminalDiagnostic {
    if !enabled {
        return TerminalDiagnostic {
            label: "Shell integration".into(),
            value: "Disabled".into(),
            level: TerminalDiagnosticLevel::Info,
            detail: Some(
                "Prompt markers, exit codes and cwd tracking stay off until shell integration is enabled."
                    .into(),
            ),
        };
    }
    let (value, level, detail) = match shell {
        TerminalShell::PowerShell | TerminalShell::Pwsh => (
            "Enabled (encoded launch command)",
            TerminalDiagnosticLevel::Ok,
            "Uses an in-memory prompt function without changing PowerShell ExecutionPolicy. Full-screen programs are left untouched.",
        ),
        TerminalShell::Bash => (
            "Enabled (PROMPT_COMMAND + PS0)",
            TerminalDiagnosticLevel::Ok,
            "Emits prompt, command-start and exit-code markers from Git Bash without modifying full-screen programs.",
        ),
        TerminalShell::Wsl => (
            "Enabled (PROMPT_COMMAND + PS0)",
            TerminalDiagnosticLevel::Ok,
            "Sources the prompt script through the WSL mount path and emits prompt, command-start and exit-code markers.",
        ),
        TerminalShell::Cmd => (
            "Enabled (PROMPT markers + input tracking)",
            TerminalDiagnosticLevel::Ok,
            "Analyzes cmd.exe prompt markers from the PROMPT environment variable and tracks submitted commands.",
        ),
        TerminalShell::Custom => (
            "Best effort (NOVA_SHELL_INTEGRATION=1)",
            TerminalDiagnosticLevel::Info,
            "Custom shells receive the integration environment variable; prompt markers require shell support.",
        ),
    };
    TerminalDiagnostic {
        label: "Shell integration".into(),
        value: value.into(),
        level,
        detail: Some(detail.into()),
    }
}

pub fn terminal_environment_report(
    config: &TerminalConfig,
    requested_profile: Option<&str>,
    workspace_root: Option<PathBuf>,
) -> TerminalEnvironmentReport {
    let profile = config.active_profile(requested_profile);
    let base_directory = workspace_root
        .or_else(|| std::env::current_dir().ok())
        .map(normalize_terminal_path);
    let custom_shell = if profile.shell == TerminalShell::Custom {
        expand_profile_template(&profile.custom_command, base_directory.as_deref())
    } else {
        String::new()
    };
    let shell_label = shell_display_name(profile.shell, &custom_shell);
    let command_line = expand_profile_template(
        &profile.command_line_with(config),
        base_directory.as_deref(),
    );
    let program = command_program(&command_line);
    let mut items = Vec::new();

    let resolved = if program.is_empty() {
        None
    } else {
        resolve_program(&program, base_directory.as_deref())
    };
    if let Some(path) = resolved {
        items.push(TerminalDiagnostic {
            label: "Executable".into(),
            value: path.display().to_string(),
            level: TerminalDiagnosticLevel::Ok,
            detail: Some(format!("Launch command: {command_line}")),
        });
    } else {
        items.push(TerminalDiagnostic {
            label: "Executable".into(),
            value: format!("Not found: {program}"),
            level: TerminalDiagnosticLevel::Error,
            detail: Some(format!(
                "{} Check the shell profile or add the executable to PATH.",
                terminal_startup_hint(profile.shell, profile.uses_remote_filesystem())
            )),
        });
    }

    if profile.cwd.trim().is_empty() {
        items.push(TerminalDiagnostic {
            label: "Working directory".into(),
            value: "Inherits the active workspace folder".into(),
            level: TerminalDiagnosticLevel::Info,
            detail: base_directory
                .as_ref()
                .map(|path| path.display().to_string()),
        });
    } else if let Some(path) = resolve_profile_cwd(&profile.cwd, base_directory.clone()) {
        items.push(TerminalDiagnostic {
            label: "Working directory".into(),
            value: path.display().to_string(),
            level: TerminalDiagnosticLevel::Ok,
            detail: Some(format!("Profile value: {}", profile.cwd.trim())),
        });
    } else {
        items.push(TerminalDiagnostic {
            label: "Working directory".into(),
            value: format!("Not found: {}", profile.cwd.trim()),
            level: TerminalDiagnosticLevel::Warning,
            detail: Some(
                "The terminal falls back to the workspace folder when this profile directory does not exist."
                    .into(),
            ),
        });
    }

    items.push(integration_diagnostic(
        profile.shell,
        config.shell_integration,
    ));

    let env_keys: Vec<&str> = profile.env.keys().map(String::as_str).collect();
    items.push(TerminalDiagnostic {
        label: "Profile environment".into(),
        value: if env_keys.is_empty() {
            "No profile overrides".into()
        } else {
            format!("{} variable(s): {}", env_keys.len(), env_keys.join(", "))
        },
        level: TerminalDiagnosticLevel::Info,
        detail: Some(
            "${workspaceFolder}, ${workspaceRoot}, %VAR% and ${env:VAR} are expanded for profile env values and paths."
                .into(),
        ),
    });

    if profile.uses_remote_filesystem() {
        let mount = config.wsl_mount_root.trim();
        items.push(TerminalDiagnostic {
            label: "Filesystem boundary".into(),
            value: "WSL or remote filesystem".into(),
            level: TerminalDiagnosticLevel::Warning,
            detail: Some(if mount.is_empty() {
                "Terminal paths belong to the WSL/remote shell. Configure a WSL mount root if local editor links should resolve."
                    .into()
            } else {
                format!(
                    "Terminal paths belong to the WSL/remote shell (mounted locally at {mount}). Local editor links can point outside the workspace."
                )
            }),
        });
    } else {
        items.push(TerminalDiagnostic {
            label: "Filesystem boundary".into(),
            value: "Local Windows filesystem".into(),
            level: TerminalDiagnosticLevel::Ok,
            detail: None,
        });
    }

    let path_entries = std::env::var("PATH")
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
        .map(|entry| entry.trim_matches('"'))
        .filter(|entry| !entry.is_empty())
        .count();
    if path_entries == 0 {
        items.push(TerminalDiagnostic {
            label: "PATH".into(),
            value: "PATH is empty".into(),
            level: TerminalDiagnosticLevel::Error,
            detail: Some("Shells need PATH entries to locate commands and executables.".into()),
        });
    } else {
        items.push(TerminalDiagnostic {
            label: "PATH".into(),
            value: format!("{path_entries} entries available"),
            level: TerminalDiagnosticLevel::Ok,
            detail: None,
        });
    }

    let validation = match config.validate_profiles() {
        Ok(()) => TerminalDiagnostic {
            label: "Profile configuration".into(),
            value: format!("{} profile(s) valid", config.effective_profiles().len()),
            level: TerminalDiagnosticLevel::Ok,
            detail: None,
        },
        Err(error) => TerminalDiagnostic {
            label: "Profile configuration".into(),
            value: error.clone(),
            level: TerminalDiagnosticLevel::Warning,
            detail: Some("Fix terminal settings before relying on profile selection.".into()),
        },
    };
    items.push(validation);

    if profile.shell == TerminalShell::Wsl || profile.uses_remote_filesystem() {
        items.push(TerminalDiagnostic {
            label: "Startup hint".into(),
            value: terminal_startup_hint(profile.shell, profile.uses_remote_filesystem()).into(),
            level: TerminalDiagnosticLevel::Info,
            detail: None,
        });
    }

    TerminalEnvironmentReport {
        profile_id: profile.id.clone(),
        profile_name: profile.display_name().to_owned(),
        shell_label,
        command_line,
        items,
    }
}
