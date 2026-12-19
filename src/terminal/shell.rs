use super::*;

pub(super) fn normalize_terminal_path(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

pub(super) fn terminal_paths_equal(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
}

pub(super) fn expand_profile_vars(text: &str) -> String {
    let mut result = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '%'
            && let Some(end) = chars[index + 1..].iter().position(|ch| *ch == '%')
        {
            let name: String = chars[index + 1..index + 1 + end].iter().collect();
            if !name.is_empty()
                && let Ok(value) = std::env::var(&name)
            {
                result.push_str(&value);
                index += end + 2;
                continue;
            }
        }
        if chars[index] == '$' && chars.get(index + 1) == Some(&'{') {
            if let Some(end) = chars[index + 2..].iter().position(|ch| *ch == '}') {
                let token: String = chars[index + 2..index + 2 + end].iter().collect();
                let name = token.strip_prefix("env:").unwrap_or(&token);
                if let Ok(value) = std::env::var(name) {
                    result.push_str(&value);
                    index += end + 3;
                    continue;
                }
            }
        }
        result.push(chars[index]);
        index += 1;
    }
    result
}

pub(super) fn expand_profile_template(text: &str, base: Option<&Path>) -> String {
    let mut expanded = text.to_owned();
    if let Some(base) = base {
        let root = base.to_string_lossy();
        expanded = expanded
            .replace("${workspaceFolder}", &root)
            .replace("${workspaceRoot}", &root);
    }
    expand_profile_vars(&expanded)
}

pub(super) fn resolve_profile_cwd(cwd: &str, base: Option<PathBuf>) -> Option<PathBuf> {
    let trimmed = cwd.trim();
    if trimmed.is_empty() {
        return base;
    }
    let expanded = expand_profile_template(trimmed, base.as_deref());
    let home = || std::env::var_os("USERPROFILE").map(PathBuf::from);
    let candidate = if let Some(rest) = expanded.strip_prefix('~') {
        let mut path = home()?;
        if !rest.is_empty() {
            path.push(rest.trim_start_matches(['\\', '/']));
        }
        path
    } else {
        let path = PathBuf::from(&expanded);
        if path.is_absolute() {
            path
        } else {
            base.unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
                .join(path)
        }
    };
    std::fs::canonicalize(&candidate)
        .ok()
        .filter(|path| path.is_dir())
        .map(normalize_terminal_path)
}

pub(super) fn directory_to_local_path(directory: &str) -> Option<PathBuf> {
    let trimmed = directory.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let slash = trimmed.replace('\\', "/");
    if let Some(rest) = slash.strip_prefix("/mnt/") {
        let mut parts = rest.splitn(2, '/');
        let drive = parts.next()?.trim();
        if drive.len() == 1 && drive.chars().all(|ch| ch.is_ascii_alphabetic()) {
            let remainder = parts.next().unwrap_or("");
            return Some(PathBuf::from(format!(
                "{}:/{}",
                drive.to_ascii_uppercase(),
                remainder
            )));
        }
    }
    if slash.len() >= 2
        && slash.as_bytes()[0].is_ascii_alphabetic()
        && slash.as_bytes()[1] == b':'
    {
        return Some(PathBuf::from(slash));
    }
    if slash.starts_with('/') {
        return None;
    }
    Some(PathBuf::from(slash))
}

pub(super) fn write_shell_script(name: &str, contents: &str) -> Option<PathBuf> {
    let directory = std::env::temp_dir().join("nova-shell-integration");
    std::fs::create_dir_all(&directory).ok()?;
    let path = directory.join(name);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(contents) {
        std::fs::write(&path, contents).ok()?;
    }
    Some(path)
}

pub(super) fn wsl_mount_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.len() >= 2
        && text.as_bytes()[0].is_ascii_alphabetic()
        && text.as_bytes()[1] == b':'
    {
        let drive = (text.as_bytes()[0] as char).to_ascii_lowercase();
        format!("/mnt/{drive}{}", &text[2..])
    } else {
        text
    }
}

fn powershell_integration_script() -> &'static str {
    r#"$global:__NovaOriginalPrompt = $function:prompt; function global:prompt { $code = if ($null -ne $global:LASTEXITCODE) { $global:LASTEXITCODE } else { 0 }; $esc = [char]27; $cwd = (Get-Location).Path.Replace('\','/'); $label = "PS $((Get-Location).Path)> "; $global:LASTEXITCODE = 0; return "$esc]133;D;$code$esc\$esc]133;A$esc\$esc]7;file://localhost/$cwd$esc\$label$esc]133;B$esc\" }"#
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(first >> 2) as usize] as char);
        output.push(TABLE[(((first & 0x03) << 4) | (second >> 4)) as usize] as char);
        output.push(if chunk.len() > 1 {
            TABLE[(((second & 0x0f) << 2) | (third >> 6)) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            TABLE[(third & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    output
}

pub(super) fn powershell_encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    base64_encode(&bytes)
}

pub(super) fn shell_integration_command_line(
    shell: TerminalShell,
    command_line: String,
) -> (String, bool) {
    match shell {
        TerminalShell::PowerShell | TerminalShell::Pwsh => {
            let encoded = powershell_encoded_command(powershell_integration_script());
            (format!("{command_line} -NoExit -EncodedCommand {encoded}"), true)
        }
        _ => (command_line, false),
    }
}

const BASH_PROMPT_SCRIPT: &str = r#"__nova_prompt_command() {
    local exit_code=$?
    printf '\033]133;D;%s\033\\\033]133;A\033\\\033]7;file://%s%s\033\\PS %s> \033]133;B\033\\' "$exit_code" "${HOSTNAME:-localhost}" "$PWD" "$PWD"
    return $exit_code
}
PROMPT_COMMAND=__nova_prompt_command
PS0="${PS0-}"$'\033]133;C\033\\'
"#;

pub(super) fn shell_integration_setup(shell: TerminalShell) -> Option<String> {
    match shell {
        TerminalShell::PowerShell | TerminalShell::Pwsh => {
            Some(powershell_integration_script().to_owned())
        }
        TerminalShell::Bash => {
            let path = write_shell_script("nova-prompt.sh", BASH_PROMPT_SCRIPT)?;
            let display = path.to_string_lossy().replace('\\', "/");
            Some(format!("source '{display}'"))
        }
        TerminalShell::Wsl => {
            let path = write_shell_script("nova-prompt.sh", BASH_PROMPT_SCRIPT)?;
            Some(format!("source '{}'", wsl_mount_path(&path)))
        }
        TerminalShell::Cmd | TerminalShell::Custom => None,
    }
}

pub(super) fn terminal_startup_hint(shell: TerminalShell, remote: bool) -> &'static str {
    if remote {
        "Hint: verify WSL or your remote shell is installed and available on PATH."
    } else {
        match shell {
            TerminalShell::PowerShell => {
                "Hint: check that powershell.exe is on PATH or choose another profile in terminal settings."
            }
            TerminalShell::Pwsh => {
                "Hint: install PowerShell 7 (pwsh) or switch to Windows PowerShell in terminal settings."
            }
            TerminalShell::Cmd => "Hint: check that cmd.exe is available on PATH.",
            TerminalShell::Bash => {
                "Hint: install Git Bash and ensure bash.exe is on PATH, or choose another profile."
            }
            TerminalShell::Custom => {
                "Hint: verify the custom shell command and arguments in terminal settings."
            }
            TerminalShell::Wsl => {
                "Hint: verify WSL is installed (wsl --install) and at least one distribution is available."
            }
        }
    }
}

pub(super) fn shell_display_name(shell: TerminalShell, custom: &str) -> String {
    match shell {
        TerminalShell::Custom => {
            let first = custom.trim().split_whitespace().next().unwrap_or("Shell");
            let cleaned = first.trim_matches('"');
            Path::new(cleaned)
                .file_stem()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("Shell")
                .to_owned()
        }
        other => other.short_label().to_owned(),
    }
}
