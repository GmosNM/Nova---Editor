use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskProcessSpec {
    pub program: String,
    pub args: Vec<String>,
    pub command_line: String,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

impl TaskProcessSpec {
    pub fn display_command(&self) -> String {
        if self.command_line.trim().is_empty() {
            let mut text = self.program.clone();
            for arg in &self.args {
                text.push(' ');
                text.push_str(arg);
            }
            text
        } else {
            self.command_line.clone()
        }
    }

    pub fn terminal_command_line(&self) -> String {
        let cmd_shell = Path::new(&self.program)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("cmd") || name.eq_ignore_ascii_case("cmd.exe")
            })
            && self.args.len() == 4
            && self.args[0].eq_ignore_ascii_case("/D")
            && self.args[1].eq_ignore_ascii_case("/S")
            && self.args[2].eq_ignore_ascii_case("/C");
        let mut line = quote_windows_argument(&self.program);
        if cmd_shell {
            for arg in &self.args[..3] {
                line.push(' ');
                line.push_str(&quote_windows_argument(arg));
            }
            line.push(' ');
            line.push_str(&self.args[3]);
        } else {
            for arg in &self.args {
                line.push(' ');
                line.push_str(&quote_windows_argument(arg));
            }
        }
        line
    }
}

fn quote_windows_argument(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".into();
    }
    if !arg.chars().any(|ch| ch.is_whitespace() || ch == '"') {
        return arg.to_owned();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
            continue;
        }
        if ch == '"' {
            quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
            quoted.push('"');
            backslashes = 0;
        } else {
            if backslashes > 0 {
                quoted.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
            }
            quoted.push(ch);
        }
    }
    if backslashes > 0 {
        quoted.push_str(&"\\".repeat(backslashes * 2));
    }
    quoted.push('"');
    quoted
}
pub fn build_task_process(
    task: &TaskDefinition,
    default_shell: TerminalShellName,
    context: &TaskVariableContext,
    extra_env: &BTreeMap<String, String>,
) -> Result<TaskProcessSpec, String> {
    let command = resolve_variables(task.command.trim(), context);
    if command.is_empty() {
        return Err(format!("Task {} has no command", task.name));
    }
    let cwd_text = resolve_variables(task.cwd.trim(), context);
    let cwd = if cwd_text.is_empty() {
        context.workspace_root.clone()
    } else {
        let candidate = PathBuf::from(&cwd_text);
        if candidate.is_absolute() {
            candidate
        } else {
            context.workspace_root.join(candidate)
        }
    };
    let mut env = resolve_task_env(&task.env, context);
    for (key, value) in extra_env {
        env.insert(key.clone(), resolve_variables(value, context));
    }
    env.insert("NOVA_TASK".into(), task.name.clone());
    env.insert("NOVA_TERMINAL".into(), "task".into());
    env.insert(
        "NOVA_WORKSPACE".into(),
        context.workspace_root.display().to_string(),
    );
    if let Some(file) = context.active_file.as_ref() {
        env.insert("NOVA_FILE".into(), file.display().to_string());
    }
    let resolved_args: Vec<String> = task
        .args
        .iter()
        .map(|arg| resolve_variables(arg, context))
        .collect();
    let command_token = if command.chars().any(char::is_whitespace)
        && !Path::new(&command).exists()
    {
        command.clone()
    } else {
        quote_task_argument(&command)
    };
    let mut tokens = vec![command_token];
    tokens.extend(resolved_args.iter().map(|arg| quote_task_argument(arg)));
    let full_command = tokens.join(" ");
    let shell = if !task.shell.trim().is_empty() {
        task.shell.trim().to_ascii_lowercase()
    } else {
        default_shell.as_str().to_owned()
    };
    let (program, shell_args) = shell_invocation(&shell, &full_command);
    Ok(TaskProcessSpec {
        program,
        args: shell_args,
        command_line: full_command,
        cwd,
        env,
    })
}

fn quote_task_argument(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".into();
    }
    if arg
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '"' | '&' | '|' | '<' | '>' | '(' | ')' | '^' | '%'))
    {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        arg.to_owned()
    }
}

fn shell_invocation(shell: &str, command: &str) -> (String, Vec<String>) {
    let normalized = shell.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized == "cmd" || normalized == "cmd.exe" {
        return (
            "cmd.exe".into(),
            vec!["/D".into(), "/S".into(), "/C".into(), command.into()],
        );
    }
    if normalized == "powershell" || normalized == "powershell.exe" {
        return (
            "powershell.exe".into(),
            vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-Command".into(),
                command.into(),
            ],
        );
    }
    if normalized == "pwsh" || normalized == "pwsh.exe" {
        return (
            "pwsh.exe".into(),
            vec![
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-Command".into(),
                command.into(),
            ],
        );
    }
    if normalized == "bash" || normalized == "bash.exe" || normalized == "gitbash" {
        return (
            "bash.exe".into(),
            vec!["-lc".into(), command.into()],
        );
    }
    if normalized == "sh" {
        return ("sh".into(), vec!["-c".into(), command.into()]);
    }
    if normalized == "wsl" || normalized == "wsl.exe" {
        return (
            "wsl.exe".into(),
            vec!["--".into(), "bash".into(), "-lc".into(), command.into()],
        );
    }
    let mut parts = shell.split_whitespace();
    let program = parts.next().unwrap_or("cmd.exe").to_owned();
    let mut args: Vec<String> = parts.map(str::to_owned).collect();
    args.push(command.to_owned());
    (program, args)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerminalShellName {
    #[default]
    Cmd,
    PowerShell,
    Pwsh,
    Bash,
    Wsl,
}

impl TerminalShellName {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cmd => "cmd",
            Self::PowerShell => "powershell",
            Self::Pwsh => "pwsh",
            Self::Bash => "bash",
            Self::Wsl => "wsl",
        }
    }

    pub fn from_terminal(shell: crate::settings::TerminalShell) -> Self {
        use crate::settings::TerminalShell;
        match shell {
            TerminalShell::PowerShell => Self::PowerShell,
            TerminalShell::Pwsh => Self::Pwsh,
            TerminalShell::Cmd => Self::Cmd,
            TerminalShell::Bash => Self::Bash,
            TerminalShell::Wsl => Self::Wsl,
            TerminalShell::Custom => Self::Cmd,
        }
    }
}
