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

#[derive(Debug)]
pub enum TaskProcessEvent {
    Output(String),
    Finished(Option<i32>),
    Error(String),
}

pub struct TaskProcessControl {
    child: Arc<Mutex<Option<Child>>>,
    job: Arc<Mutex<Option<OwnedHandle>>>,
    receiver: Receiver<TaskProcessEvent>,
    finished: bool,
}

impl TaskProcessControl {
    pub fn spawn(spec: TaskProcessSpec, limit: usize) -> Result<Self, String> {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(&spec.program);
        let cmd_shell = Path::new(&spec.program)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.eq_ignore_ascii_case("cmd")
                    || name.eq_ignore_ascii_case("cmd.exe")
            })
            && spec.args.len() == 4
            && spec.args[0].eq_ignore_ascii_case("/D")
            && spec.args[1].eq_ignore_ascii_case("/S")
            && spec.args[2].eq_ignore_ascii_case("/C");
        if cmd_shell {
            command.args(&spec.args[..3]);
            command.raw_arg(&spec.args[3]);
        } else {
            command.args(&spec.args);
        }
        command
            .current_dir(&spec.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        command.env("NOVA_TERMINAL", "task");
        command.creation_flags(0x0800_0000);
        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not start task: {error}"))?;
        let job = crate::terminal::create_process_job(&child).ok();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (sender, receiver) = mpsc::channel();
        let child_shared = Arc::new(Mutex::new(Some(child)));
        let job_shared = Arc::new(Mutex::new(job));
        let reader_sender = sender.clone();
        let mut readers = Vec::new();
        if let Some(stdout) = stdout {
            readers.push(spawn_reader(stdout, reader_sender.clone(), limit));
        }
        if let Some(stderr) = stderr {
            readers.push(spawn_reader(stderr, reader_sender.clone(), limit));
        }
        drop(reader_sender);
        let wait_child = child_shared.clone();
        let wait_sender = sender;
        thread::spawn(move || {
            let status = loop {
                let result = {
                    let mut guard = wait_child.lock().unwrap_or_else(|poison| poison.into_inner());
                    match guard.as_mut() {
                        Some(child) => child.try_wait(),
                        None => {
                            let _ = wait_sender.send(TaskProcessEvent::Finished(None));
                            return;
                        }
                    }
                };
                match result {
                    Ok(Some(status)) => break status.code(),
                    Ok(None) => thread::sleep(Duration::from_millis(25)),
                    Err(error) => {
                        let _ = wait_sender.send(TaskProcessEvent::Error(error.to_string()));
                        break Some(-1);
                    }
                }
            };
            for reader in readers {
                let _ = reader.join();
            }
            let _ = wait_sender.send(TaskProcessEvent::Finished(status));
        });
        Ok(Self {
            child: child_shared,
            job: job_shared,
            receiver,
            finished: false,
        })
    }

    pub fn try_recv(&self) -> Option<TaskProcessEvent> {
        match self.receiver.try_recv() {
            Ok(event) => Some(event),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => None,
        }
    }

    #[cfg(test)]
    pub fn mark_finished(&mut self) {
        self.finished = true;
    }

    pub fn stop(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        let job = self
            .job
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        if let Some(job) = job {
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(
                    job.as_raw_handle(),
                    1,
                );
            }
            return;
        }
        let mut child = self.child.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(child) = child.as_mut() {
            let _ = child.kill();
        }
    }

}

impl Drop for TaskProcessControl {
    fn drop(&mut self) {
        if !self.finished {
            self.stop();
        }
    }
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    sender: Sender<TaskProcessEvent>,
    limit: usize,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buffer)
                        .trim_end_matches(['\r', '\n'])
                        .to_owned();
                    let mut line = if line.len() > limit {
                        let mut cut = limit;
                        while cut > 0 && !line.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        format!("{}…", &line[..cut])
                    } else {
                        line
                    };
                    line.push('\n');
                    if sender.send(TaskProcessEvent::Output(line)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    })
}
