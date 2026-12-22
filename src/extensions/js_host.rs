use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::ExtensionManager;
use super::manifest::{self, Capability, StatusAlignment};
use super::registry::InstalledExtension;

const MAX_PROTOCOL_LINE_BYTES: usize = 16 * 1024 * 1024;
const MAX_JS_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_READ_DIR_ENTRIES: usize = 4096;
const MAX_JS_HOSTS: usize = 16;
const MAX_STDERR_TAIL: usize = 40;
const ACTIVATION_TIMEOUT: Duration = Duration::from_secs(20);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
const DEACTIVATE_TIMEOUT: Duration = Duration::from_secs(3);
const IDLE_SHUTDOWN: Duration = Duration::from_secs(5 * 60);
const NODE_OLD_SPACE_MB: &str = "256";

const RUNTIME_FILES: &[(&str, &str)] = &[
    ("package.json", include_str!("js_runtime/package.json")),
    ("transport.js", include_str!("js_runtime/transport.js")),
    ("host_context.js", include_str!("js_runtime/host_context.js")),
    ("runtime.js", include_str!("js_runtime/runtime.js")),
    ("language_host.js", include_str!("js_runtime/language_host.js")),
    ("nova.js", include_str!("js_runtime/nova.js")),
    ("nova.mjs", include_str!("js_runtime/nova.mjs")),
    ("host.js", include_str!("js_runtime/host.js")),
];

#[derive(Debug, Clone)]
pub struct JsNotification {
    pub extension_id: String,
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct DynamicStatusItem {
    pub extension_id: String,
    pub id: String,
    pub text: String,
    pub tooltip: String,
    pub alignment: StatusAlignment,
    pub command: String,
    pub priority: i32,
}

enum JsHostEvent {
    Message(Value),
    Stderr(String),
    Closed,
}

pub struct JsExtensionHost {
    extension_id: String,
    extension_path: PathBuf,
    child: Child,
    stdin: Option<ChildStdin>,
    receiver: Receiver<JsHostEvent>,
    next_id: u64,
    activated: bool,
    alive: bool,
    workspace_root: Option<PathBuf>,
    pub(super) workspace_trusted: bool,
    recent_stderr: VecDeque<String>,
    pub(super) synced_roots: Vec<String>,
    pub(super) synced_configuration: Option<BTreeMap<String, Value>>,
    pub(super) last_activity: Instant,
    pending_commands: std::collections::HashMap<u64, String>,
}

impl JsExtensionHost {
    fn spawn(
        extension: &InstalledExtension,
        node: &Path,
        runtime_dir: &Path,
        workspace_root: Option<&Path>,
        node_args: &[String],
    ) -> Result<Self, String> {
        let host_script = runtime_dir.join("host.js");
        if !host_script.is_file() {
            return Err(format!(
                "JavaScript runtime is missing {}",
                host_script.display()
            ));
        }
        let extension_path = std::fs::canonicalize(&extension.path)
            .unwrap_or_else(|_| extension.path.clone());
        let mut command = Command::new(node);
        command.args(node_args);
        command.arg(&host_script);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let cwd = workspace_root
            .filter(|path| path.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| extension_path.clone());
        command.current_dir(cwd);
        command.env("NOVA_JS_HOST", "1");
        command.env("NOVA_EXTENSION_ID", extension.id());
        command.env("NOVA_EXTENSION_PATH", &extension_path);
        command.env("NODE_PATH", node_path_with_extension(&extension_path));
        if let Ok(exe) = std::env::current_exe()
            && let Some(parent) = exe.parent()
        {
            command.env("NOVA_APP_ROOT", parent);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|error| {
            format!(
                "Could not start Node.js extension host using {}: {error}",
                node.display()
            )
        })?;
        let stdin = child.stdin.take();
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Node.js extension host stdout was not available".to_string());
        };
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Node.js extension host stderr was not available".to_string());
        };
        let (sender, receiver) = mpsc::channel();
        let stdout_sender = sender.clone();
        std::thread::spawn(move || read_stdout(stdout, stdout_sender));
        std::thread::spawn(move || read_stderr(stderr, sender));
        Ok(Self {
            extension_id: extension.id(),
            extension_path,
            child,
            stdin,
            receiver,
            next_id: 1,
            activated: false,
            alive: true,
            workspace_root: workspace_root.map(Path::to_path_buf),
            workspace_trusted: false,
            recent_stderr: VecDeque::new(),
            synced_roots: Vec::new(),
            synced_configuration: None,
            last_activity: Instant::now(),
            pending_commands: std::collections::HashMap::new(),
        })
    }

    fn allocate_request_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    pub(super) fn send_message(&mut self, value: &Value) -> Result<(), String> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("JavaScript extension host input is closed".to_string());
        };
        let mut line = serde_json::to_string(value)
            .map_err(|error| format!("encode host message: {error}"))?;
        if line.len() > MAX_PROTOCOL_LINE_BYTES {
            return Err("host message is too large".to_string());
        }
        line.push('\n');
        self.last_activity = Instant::now();
        stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.flush())
            .map_err(|error| format!("write to JavaScript extension host: {error}"))
    }

    fn is_alive(&mut self) -> bool {
        if !self.alive {
            return false;
        }
        match self.child.try_wait() {
            Ok(Some(_)) => {
                self.alive = false;
                false
            }
            Ok(None) => true,
            Err(_) => true,
        }
    }

    fn note_stderr(&mut self, line: String) {
        self.recent_stderr.push_back(line);
        while self.recent_stderr.len() > MAX_STDERR_TAIL {
            self.recent_stderr.pop_front();
        }
    }

    fn stderr_tail(&self) -> String {
        self.recent_stderr
            .iter()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn terminate(&mut self) {
        self.alive = false;
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_stdout(stdout: std::process::ChildStdout, sender: Sender<JsHostEvent>) {
    let mut reader = BufReader::new(stdout);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => {
                let _ = sender.send(JsHostEvent::Closed);
                break;
            }
            Ok(_) => {
                while matches!(buffer.last(), Some(b'\n' | b'\r')) {
                    buffer.pop();
                }
                if buffer.is_empty() {
                    continue;
                }
                if buffer.len() > MAX_PROTOCOL_LINE_BYTES {
                    let _ = sender.send(JsHostEvent::Stderr(format!(
                        "[js-host] dropped oversized protocol message ({} bytes)",
                        buffer.len()
                    )));
                    continue;
                }
                match serde_json::from_slice::<Value>(&buffer) {
                    Ok(value) => {
                        let _ = sender.send(JsHostEvent::Message(value));
                    }
                    Err(error) => {
                        let _ = sender.send(JsHostEvent::Stderr(format!(
                            "[js-host] invalid protocol message: {error}"
                        )));
                    }
                }
            }
            Err(error) => {
                let _ = sender.send(JsHostEvent::Stderr(format!(
                    "[js-host] stdout read error: {error}"
                )));
                let _ = sender.send(JsHostEvent::Closed);
                break;
            }
        }
    }
}

fn read_stderr(stderr: std::process::ChildStderr, sender: Sender<JsHostEvent>) {
    let mut reader = BufReader::new(stderr);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {
                while matches!(buffer.last(), Some(b'\n' | b'\r')) {
                    buffer.pop();
                }
                if buffer.is_empty() {
                    continue;
                }
                let line = String::from_utf8_lossy(&buffer);
                let mut text = line.trim_end().to_string();
                if text.len() > 4000 {
                    text.truncate(4000);
                    text.push_str("... (truncated)");
                }
                let _ = sender.send(JsHostEvent::Stderr(text));
            }
            Err(_) => break,
        }
    }
}

pub fn ensure_runtime_files(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join("js_runtime");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("create JS runtime directory {}: {error}", dir.display()))?;
    for (name, content) in RUNTIME_FILES {
        let path = dir.join(name);
        let needs_write = match std::fs::read_to_string(&path) {
            Ok(existing) => existing != *content,
            Err(_) => true,
        };
        if needs_write {
            std::fs::write(&path, content)
                .map_err(|error| format!("write JS runtime file {}: {error}", path.display()))?;
        }
    }
    Ok(dir)
}

fn node_path_with_extension(extension_path: &Path) -> std::ffi::OsString {
    let mut entries = vec![extension_path.join("node_modules"), extension_path.to_path_buf()];
    if let Some(existing) = std::env::var_os("NODE_PATH") {
        entries.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(entries).unwrap_or_else(|_| extension_path.as_os_str().to_os_string())
}

pub fn find_node_executable() -> Result<PathBuf, String> {
    if let Some(override_path) = std::env::var_os("NOVA_NODE") {
        let text = override_path.to_string_lossy().trim().to_string();
        if !text.is_empty() {
            let path = PathBuf::from(&text);
            if path.is_absolute() || path.components().count() > 1 {
                if path.is_file() {
                    return Ok(path);
                }
                return Err(format!(
                    "NOVA_NODE points to '{}', which is not a file",
                    path.display()
                ));
            }
            if let Some(found) = find_node_on_path(&text) {
                return Ok(found);
            }
            return Err(format!("NOVA_NODE='{text}' was not found on PATH"));
        }
    }
    for candidate in bundled_node_candidates() {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let mut embedded_error = None;
    if let Ok(exe) = std::env::current_exe()
        && let Ok(data_dir) = crate::platform::paths::data_dir()
    {
        match crate::platform::node_bundle::extract_embedded_node(&exe, &data_dir) {
            Ok(Some(path)) => return Ok(path),
            Ok(None) => {}
            Err(error) => embedded_error = Some(error),
        }
    }
    for name in node_command_names() {
        if let Some(found) = find_node_on_path(name) {
            return Ok(found);
        }
    }
    #[cfg(windows)]
    {
        for candidate in standard_windows_node_paths() {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(error) = embedded_error {
        return Err(format!(
            "Node.js was not found and the bundled Node.js runtime could not be extracted: {error}"
        ));
    }
    Err("Node.js was not found. Bundle Node.js next to Nova (`node/node.exe` or `resources/node/node.exe`), install Node.js LTS and make sure `node` is on PATH, or set NOVA_NODE to the Node executable.".to_string())
}

fn bundled_node_candidates() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        roots.push(parent.to_path_buf());
    }
    if let Some(app_root) = std::env::var_os("NOVA_APP_ROOT") {
        let path = PathBuf::from(app_root);
        if !path.as_os_str().is_empty() {
            roots.push(path);
        }
    }
    if let Ok(data_dir) = crate::platform::paths::data_dir() {
        roots.push(data_dir);
    }
    let mut candidates = Vec::new();
    for root in roots {
        for relative in bundled_node_relative_paths() {
            let candidate = root.join(relative);
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

fn bundled_node_relative_paths() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &[
            "node.exe",
            "node/node.exe",
            "node/bin/node.exe",
            "resources/node/node.exe",
            "resources/node/bin/node.exe",
            "runtime/node/node.exe",
            "runtime/node.exe",
        ]
    }
    #[cfg(not(windows))]
    {
        &[
            "node",
            "node/bin/node",
            "node/node",
            "resources/node/bin/node",
            "runtime/node/bin/node",
        ]
    }
}

fn node_supports_allow_addons(node: &Path) -> bool {
    let mut command = Command::new(node);
    command
        .arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .output()
        .ok()
        .filter(|output| output.status.success())
        .is_some_and(|output| String::from_utf8_lossy(&output.stdout).contains("--allow-addons"))
}

fn node_command_names() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &["node.exe", "node.cmd", "node"]
    }
    #[cfg(not(windows))]
    {
        &["node"]
    }
}

fn find_node_on_path(name: &str) -> Option<PathBuf> {
    let mut candidates = vec![name.to_string()];
    #[cfg(windows)]
    {
        if !name.to_ascii_lowercase().ends_with(".exe")
            && !name.to_ascii_lowercase().ends_with(".cmd")
            && !name.to_ascii_lowercase().ends_with(".bat")
        {
            candidates.insert(0, format!("{name}.exe"));
        }
    }
    let path_value = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_value) {
        for candidate in &candidates {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(windows)]
fn standard_windows_node_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for base in [
        std::env::var_os("ProgramFiles"),
        std::env::var_os("ProgramFiles(x86)"),
    ]
    .into_iter()
    .flatten()
    {
        paths.push(PathBuf::from(base).join("nodejs").join("node.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        paths.push(
            PathBuf::from(local)
                .join("Programs")
                .join("nodejs")
                .join("node.exe"),
        );
    }
    paths
}

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(text) = path.to_str() {
            if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                return PathBuf::from(format!(r"\\{rest}"));
            }
            if let Some(rest) = text.strip_prefix(r"\\?\") {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

fn canonical_workspace_root(root: Option<&Path>) -> Option<PathBuf> {
    let root = root?;
    if let Ok(canonical) = std::fs::canonicalize(root) {
        if canonical.is_dir() {
            return Some(strip_windows_verbatim_prefix(canonical));
        }
    }
    if root.is_dir() {
        Some(root.to_path_buf())
    } else {
        None
    }
}

struct RemoteWorkspaceContext {
    name: String,
    authority: String,
    mappings: Vec<Value>,
}

fn strip_prefix_ascii_case_insensitive<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|candidate| candidate.eq_ignore_ascii_case(prefix))
        .map(|_| &text[prefix.len()..])
}

fn wsl_unc_folder(path: &Path) -> Option<(String, String)> {
    let normalized = path.to_string_lossy().replace('/', "\\");
    let rest = strip_prefix_ascii_case_insensitive(&normalized, r"\\wsl$\")
        .or_else(|| strip_prefix_ascii_case_insensitive(&normalized, r"\\wsl.localhost\"))?;
    let (distro, tail) = match rest.split_once('\\') {
        Some((distro, tail)) => (distro, tail),
        None => (rest, ""),
    };
    if distro.trim().is_empty() {
        return None;
    }
    let tail = tail.trim_matches('\\');
    let remote_path = if tail.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", tail.replace('\\', "/"))
    };
    Some((distro.to_string(), remote_path))
}

fn derive_remote_context(folders: &[PathBuf]) -> RemoteWorkspaceContext {
    let mut mappings = Vec::new();
    let mut wsl_distro: Option<String> = None;
    for folder in folders {
        if let Some((distro, remote_root)) = wsl_unc_folder(folder) {
            let authority = format!("wsl+{distro}");
            wsl_distro.get_or_insert(distro);
            mappings.push(json!({
                "authority": authority,
                "remoteRoot": remote_root,
                "localRoot": folder.display().to_string(),
            }));
        }
    }
    let explicit_name = std::env::var("NOVA_REMOTE_NAME").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let explicit_authority = std::env::var("NOVA_REMOTE_AUTHORITY").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if explicit_authority.is_some() || explicit_name.is_some() {
        let authority = explicit_authority.unwrap_or_default();
        let name = explicit_name.unwrap_or_else(|| {
            if authority.starts_with("wsl") {
                "wsl".to_string()
            } else {
                "ssh-remote".to_string()
            }
        });
        return RemoteWorkspaceContext {
            name,
            authority,
            mappings,
        };
    }
    if let Some(distro) = wsl_distro {
        return RemoteWorkspaceContext {
            name: "wsl".to_string(),
            authority: format!("wsl+{distro}"),
            mappings,
        };
    }
    let ssh_session = ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    if ssh_session {
        let host = std::env::var("HOSTNAME")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| std::env::var("COMPUTERNAME").ok().filter(|value| !value.trim().is_empty()))
            .unwrap_or_else(|| "ssh".to_string());
        return RemoteWorkspaceContext {
            name: "ssh-remote".to_string(),
            authority: format!("ssh-remote+{host}"),
            mappings,
        };
    }
    RemoteWorkspaceContext {
        name: String::new(),
        authority: String::new(),
        mappings,
    }
}

fn path_within_root(root: &Path, path: &Path) -> bool {
    #[cfg(windows)]
    {
        let root_parts: Vec<String> = root
            .components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        let path_parts: Vec<String> = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        path_parts.len() >= root_parts.len()
            && path_parts[..root_parts.len()] == root_parts[..]
    }
    #[cfg(not(windows))]
    {
        path.starts_with(root)
    }
}

fn resolve_path_under_root(
    root: &Path,
    raw: &str,
    allow_missing: bool,
    unavailable_label: &str,
    escape_label: &str,
    not_found_label: &str,
    invalid_label: &str,
) -> Result<PathBuf, String> {
    let canonical_root = std::fs::canonicalize(root)
        .map_err(|error| format!("{unavailable_label} is unavailable: {error}"))?;
    if raw.trim().is_empty() || raw.contains('\0') {
        return Err(format!("invalid {invalid_label} path"));
    }
    let candidate_input = Path::new(raw);
    let candidate = if candidate_input.is_absolute() {
        candidate_input.to_path_buf()
    } else {
        canonical_root.join(candidate_input)
    };
    if let Ok(canonical) = std::fs::canonicalize(&candidate) {
        if !path_within_root(&canonical_root, &canonical) {
            return Err(format!("path '{raw}' escapes the {escape_label}"));
        }
        return Ok(canonical);
    }
    if !allow_missing {
        return Err(format!("path '{raw}' was not found in the {not_found_label}"));
    }
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut current = candidate;
    loop {
        match std::fs::canonicalize(&current) {
            Ok(canonical) => {
                if !path_within_root(&canonical_root, &canonical) {
                    return Err(format!("path '{raw}' escapes the {escape_label}"));
                }
                let mut resolved = canonical;
                for part in missing.iter().rev() {
                    resolved.push(part);
                }
                return Ok(resolved);
            }
            Err(_) => {
                let Some(name) = current.file_name() else {
                    return Err(format!("path '{raw}' escapes the {escape_label}"));
                };
                let name = name.to_os_string();
                missing.push(name);
                let Some(parent) = current.parent() else {
                    return Err(format!("path '{raw}' escapes the {escape_label}"));
                };
                if parent == current {
                    return Err(format!("path '{raw}' escapes the {escape_label}"));
                }
                current = parent.to_path_buf();
            }
        }
    }
}

fn resolve_workspace_path(
    workspace_root: Option<&Path>,
    raw: &str,
    allow_missing: bool,
) -> Result<PathBuf, String> {
    let root = workspace_root
        .ok_or_else(|| "no workspace folder is open".to_string())?;
    resolve_path_under_root(
        root,
        raw,
        allow_missing,
        "workspace folder",
        "workspace folder",
        "workspace",
        "workspace",
    )
}

fn resolve_workspace_or_extra_path(
    workspace_root: Option<&Path>,
    extra_roots: &[PathBuf],
    raw: &str,
    allow_missing: bool,
    extra_label: &str,
) -> Result<PathBuf, String> {
    match resolve_workspace_path(workspace_root, raw, allow_missing) {
        Ok(path) => Ok(path),
        Err(workspace_error) => {
            for root in extra_roots {
                if let Ok(path) = resolve_path_under_root(
                    root,
                    raw,
                    allow_missing,
                    extra_label,
                    extra_label,
                    extra_label,
                    extra_label,
                ) {
                    return Ok(path);
                }
            }
            Err(workspace_error)
        }
    }
}

fn copy_path_recursive(source: &Path, target: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(source)
        .map_err(|error| format!("stat {}: {error}", source.display()))?;
    if metadata.is_dir() {
        std::fs::create_dir_all(target)
            .map_err(|error| format!("create directory {}: {error}", target.display()))?;
        let entries = std::fs::read_dir(source)
            .map_err(|error| format!("read directory {}: {error}", source.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            copy_path_recursive(&entry.path(), &target.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create directory {}: {error}", parent.display()))?;
    }
    std::fs::copy(source, target).map_err(|error| {
        format!(
            "copy {} to {}: {error}",
            source.display(),
            target.display()
        )
    })?;
    Ok(())
}

pub(super) fn require_param_str(params: &Value, key: &str) -> Result<String, String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("missing string parameter `{key}`"))
}

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut truncated: String = value.chars().take(max_chars).collect();
    truncated.push_str("...");
    truncated
}

fn millis(time: std::io::Result<SystemTime>) -> u64 {
    time.ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

impl ExtensionManager {
    pub fn record_extension_log(&mut self, extension_id: &str, level: &str, message: &str) {
        self.registry
            .append_log(extension_id, &[format!("[{level}] {message}")]);
        self.js_notifications.push(JsNotification {
            extension_id: extension_id.to_string(),
            level: level.to_string(),
            message: message.to_string(),
        });
    }

    pub fn take_js_notifications(&mut self) -> Vec<JsNotification> {
        std::mem::take(&mut self.js_notifications)
    }

    pub fn take_js_command_results(&mut self) -> Vec<(String, String, Result<String, String>)> {
        std::mem::take(&mut self.js_command_results)
    }

    pub fn dynamic_status_items(&self) -> Vec<DynamicStatusItem> {
        let mut items: Vec<DynamicStatusItem> = self
            .js_status_items
            .values()
            .flat_map(|items| items.values().cloned())
            .collect();
        items.sort_by(|left, right| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| left.id.cmp(&right.id))
        });
        items
    }

    pub fn has_js_hosts(&self) -> bool {
        !self.js_hosts.is_empty()
    }

    #[cfg(test)]
    pub fn js_host_count(&self) -> usize {
        self.js_hosts.len()
    }

    pub fn shutdown_all_js_hosts(&mut self) {
        let ids = self.js_hosts.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            self.shutdown_js_host(&id);
        }
    }

    pub fn shutdown_js_host(&mut self, extension_id: &str) {
        self.js_status_items.remove(extension_id);
        self.cleanup_js_extension_state(extension_id);
        let Some(mut host) = self.js_hosts.remove(extension_id) else {
            return;
        };
        if host.alive && host.is_alive() && host.activated {
            let request_id = host.allocate_request_id();
            let message = json!({
                "id": request_id,
                "method": "deactivate",
                "params": {},
            });
            if host.send_message(&message).is_ok() {
                let deadline = Instant::now() + DEACTIVATE_TIMEOUT;
                loop {
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    match host
                        .receiver
                        .recv_timeout(deadline.saturating_duration_since(now))
                    {
                        Ok(JsHostEvent::Message(value)) => {
                            if let Some(method) = value.get("method").and_then(Value::as_str) {
                                let method = method.to_string();
                                let params = value.get("params").cloned().unwrap_or(Value::Null);
                                if let Some(request_id_value) = value.get("id").cloned() {
                                    let result = self.handle_js_host_request(
                                        &host.extension_id,
                                        host.workspace_root.as_deref(),
                                        host.workspace_trusted,
                                        &method,
                                        params,
                                    );
                                    let response = match result {
                                        Ok(result) => {
                                            json!({ "id": request_id_value, "result": result })
                                        }
                                        Err(error) => json!({
                                            "id": request_id_value,
                                            "error": { "message": error },
                                        }),
                                    };
                                    if let Err(error) = host.send_message(&response) {
                                        self.registry.append_log(
                                            extension_id,
                                            &[format!(
                                                "[js-host] ERROR failed to reply during deactivate: {error}"
                                            )],
                                        );
                                        break;
                                    }
                                } else {
                                    self.handle_js_host_notification(
                                        &host.extension_id,
                                        host.workspace_trusted,
                                        &method,
                                        params,
                                    );
                                }
                            } else if value.get("id").and_then(Value::as_u64) == Some(request_id) {
                                if let Some(error) = value.get("error") {
                                    let text = error
                                        .get("message")
                                        .and_then(Value::as_str)
                                        .unwrap_or("deactivate failed");
                                    self.registry.append_log(
                                        extension_id,
                                        &[format!("[deactivate] ERROR {text}")],
                                    );
                                }
                                break;
                            }
                        }
                        Ok(JsHostEvent::Stderr(line)) => {
                            self.registry.append_log(
                                extension_id,
                                &[format!("[stderr] {line}")],
                            );
                            host.note_stderr(line);
                        }
                        Ok(JsHostEvent::Closed) => break,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            }
        }
        host.terminate();
    }

    pub fn poll_js_hosts(&mut self, workspace_root: Option<&Path>, workspace_trusted: bool) {
        let mut pump = |_manager: &mut ExtensionManager| {};
        self.poll_js_hosts_inner(workspace_root, workspace_trusted, &mut pump);
    }

    pub fn poll_js_hosts_with_pump(
        &mut self,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        pump: &mut dyn FnMut(&mut ExtensionManager),
    ) {
        self.poll_js_hosts_inner(workspace_root, workspace_trusted, pump);
    }

    fn poll_js_hosts_inner<F: FnMut(&mut ExtensionManager) + ?Sized>(
        &mut self,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        pump: &mut F,
    ) {
        let root = canonical_workspace_root(workspace_root);
        let ids = self.js_hosts.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            let should_stop = match self.registry.get(&id) {
                Some(extension) => {
                    let main_ok = extension
                        .manifest
                        .main
                        .as_deref()
                        .is_some_and(manifest::is_javascript_entry_point);
                    if !extension.enabled
                        || !extension.manifest.activation_allowed(workspace_trusted)
                        || !main_ok
                    {
                        true
                    } else if let Some(host) = self.js_hosts.get(&id) {
                        let canonical_path = std::fs::canonicalize(&extension.path)
                            .unwrap_or_else(|_| extension.path.clone());
                        host.extension_path != canonical_path || host.workspace_root != root
                    } else {
                        true
                    }
                }
                None => true,
            };
            if should_stop {
                self.shutdown_js_host(&id);
                continue;
            }
            let idle = self.js_hosts.get(&id).is_some_and(|host| {
                host.activated && host.last_activity.elapsed() >= IDLE_SHUTDOWN
            }) && !self.has_pending_js_requests(&id);
            if idle {
                self.registry.append_log(
                    &id,
                    &["[js-host] INFO shutting down idle extension host".to_string()],
                );
                self.shutdown_js_host(&id);
                continue;
            }
            let Some(mut host) = self.js_hosts.remove(&id) else {
                continue;
            };
            let mut alive = host.is_alive();
            let mut processed = 0usize;
            while alive && processed < 128 {
                match host.receiver.try_recv() {
                    Ok(JsHostEvent::Message(value)) => {
                        processed += 1;
                        host.last_activity = Instant::now();
                        self.process_host_message(&mut host, value);
                    }
                    Ok(JsHostEvent::Stderr(line)) => {
                        processed += 1;
                        host.last_activity = Instant::now();
                        self.registry
                            .append_log(&id, &[format!("[stderr] {line}")]);
                        host.note_stderr(line);
                    }
                    Ok(JsHostEvent::Closed) => {
                        processed += 1;
                        host.alive = false;
                        alive = false;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        host.alive = false;
                        alive = false;
                    }
                }
            }
            if alive && host.is_alive() {
                self.js_hosts.insert(id, host);
            } else {
                let unexpected = host.activated;
                let tail = host.stderr_tail();
                self.fail_pending_commands(&mut host, "extension host exited before command completed");
                host.terminate();
                self.js_status_items.remove(&id);
                self.cleanup_js_extension_state(&id);
                if unexpected {
                    let message = if tail.is_empty() {
                        format!("Extension host for {id} exited unexpectedly")
                    } else {
                        format!("Extension host for {id} exited unexpectedly: {tail}")
                    };
                    self.registry
                        .append_log(&id, &[format!("[js-host] ERROR {message}")]);
                    self.js_notifications.push(JsNotification {
                        extension_id: id.clone(),
                        level: "error".to_string(),
                        message,
                    });
                    if self.record_js_crash(&id) {
                        self.registry.append_log(
                            &id,
                            &["[js-host] INFO restart scheduled".to_string()],
                        );
                    } else {
                        self.registry.append_log(
                            &id,
                            &["[js-host] ERROR restart limit reached; waiting for an explicit activation event".to_string()],
                        );
                    }
                }
            }
        }
        let restart_ids = std::mem::take(&mut self.js_bridge.restart_requests)
            .into_iter()
            .collect::<Vec<_>>();
        for id in restart_ids {
            let Some(extension) = self.registry.get(&id).cloned() else {
                continue;
            };
            match self.activate_js_host_internal_with_pump(
                &extension,
                root.as_deref(),
                workspace_trusted,
                "restart",
                pump,
            ) {
                Ok(()) => self
                    .registry
                    .append_log(&id, &["[js-host] INFO restarted after crash".to_string()]),
                Err(error) => self
                    .registry
                    .append_log(&id, &[format!("[js-host] ERROR restart failed: {error}")]),
            }
        }
        self.poll_js_activation(root.as_deref(), workspace_trusted, pump);
    }

    fn record_js_host_crash(&mut self, extension_id: &str, reason: &str) {
        if self.record_js_crash(extension_id) {
            self.registry.append_log(
                extension_id,
                &[format!("[js-host] INFO restart scheduled after {reason}")],
            );
        } else {
            self.registry.append_log(
                extension_id,
                &[format!(
                    "[js-host] ERROR restart limit reached after {reason}"
                )],
            );
        }
    }

    fn record_async_command_response(&mut self, host: &mut JsExtensionHost, value: &Value) -> bool {
        let Some(id) = value.get("id").and_then(Value::as_u64) else {
            return false;
        };
        let Some(command) = host.pending_commands.remove(&id) else {
            return false;
        };
        let result = if let Some(error) = value.get("error") {
            let text = error
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| error.to_string());
            Err(text)
        } else {
            match value.get("result").cloned().unwrap_or(Value::Null) {
                Value::Null => Ok(String::new()),
                Value::String(text) => Ok(text),
                other => Ok(other.to_string()),
            }
        };
        self.js_command_results
            .push((host.extension_id.clone(), command, result));
        true
    }

    fn fail_pending_commands(&mut self, host: &mut JsExtensionHost, reason: &str) {
        let commands = std::mem::take(&mut host.pending_commands);
        for (_, command) in commands {
            self.js_command_results.push((
                host.extension_id.clone(),
                command,
                Err(reason.to_string()),
            ));
        }
    }

    fn process_host_message(&mut self, host: &mut JsExtensionHost, value: Value) {
        let Some(method) = value.get("method").and_then(Value::as_str) else {
            self.record_async_command_response(host, &value);
            return;
        };
        let method = method.to_string();
        let params = value.get("params").cloned().unwrap_or(Value::Null);
        if let Some(request_id) = value.get("id").cloned() {
            let result = self.handle_js_host_request(
                &host.extension_id,
                host.workspace_root.as_deref(),
                host.workspace_trusted,
                &method,
                params,
            );
            let response = match result {
                Ok(result) => json!({ "id": request_id, "result": result }),
                Err(error) => json!({
                    "id": request_id,
                    "error": { "message": error },
                }),
            };
            if let Err(error) = host.send_message(&response) {
                self.registry.append_log(
                    &host.extension_id,
                    &[format!("[js-host] ERROR failed to reply to `{method}`: {error}")],
                );
            }
        } else {
            self.handle_js_host_notification(
                &host.extension_id,
                host.workspace_trusted,
                &method,
                params,
            );
        }
    }

    pub(super) fn request_js_host(
        &mut self,
        extension_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let mut pump = |_manager: &mut ExtensionManager| {};
        self.request_js_host_with_pump(extension_id, method, params, timeout, &mut pump)
    }

    fn request_js_host_with_pump<F: FnMut(&mut ExtensionManager) + ?Sized>(
        &mut self,
        extension_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
        pump: &mut F,
    ) -> Result<Value, String> {
        let Some(mut host) = self.js_hosts.remove(extension_id) else {
            return Err(format!(
                "JavaScript extension host for `{extension_id}` is not running"
            ));
        };
        let request_id = host.allocate_request_id();
        let message = json!({
            "id": request_id,
            "method": method,
            "params": params,
        });
        if let Err(error) = host.send_message(&message) {
            let was_activated = host.activated;
            host.terminate();
            self.js_status_items.remove(extension_id);
            self.cleanup_js_extension_state(extension_id);
            if was_activated {
                self.record_js_host_crash(extension_id, "disconnected");
            }
            return Err(format!(
                "could not send `{method}` to JavaScript extension host: {error}"
            ));
        }
        let deadline = Instant::now() + timeout;
        let mut fatal = false;
        let mut next_pump = Instant::now();
        let response = loop {
            let now = Instant::now();
            if now >= deadline {
                host.terminate();
                fatal = true;
                if host.activated {
                    self.record_js_host_crash(
                        extension_id,
                        &format!("timed out handling `{method}`"),
                    );
                }
                break Err(format!(
                    "JavaScript extension host did not respond to `{method}` within {}s",
                    timeout.as_secs()
                ));
            }
            if now >= next_pump {
                self.js_hosts.insert(extension_id.to_string(), host);
                pump(self);
                let Some(restored) = self.js_hosts.remove(extension_id) else {
                    self.js_status_items.remove(extension_id);
                    self.cleanup_js_extension_state(extension_id);
                    return Err(format!(
                        "JavaScript extension host for `{extension_id}` stopped while handling `{method}`"
                    ));
                };
                host = restored;
                next_pump = Instant::now() + Duration::from_millis(15);
            }
            let now = Instant::now();
            let wait = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(20));
            match host.receiver.recv_timeout(wait) {
                Ok(JsHostEvent::Message(value)) => {
                    host.last_activity = Instant::now();
                    next_pump = Instant::now();
                    if let Some(incoming_method) = value.get("method").and_then(Value::as_str) {
                        let incoming_method = incoming_method.to_string();
                        let incoming_params = value.get("params").cloned().unwrap_or(Value::Null);
                        if let Some(request_id_value) = value.get("id").cloned() {
                            let result = self.handle_js_host_request(
                                &host.extension_id,
                                host.workspace_root.as_deref(),
                                host.workspace_trusted,
                                &incoming_method,
                                incoming_params,
                            );
                            let reply = match result {
                                Ok(result) => {
                                    json!({ "id": request_id_value, "result": result })
                                }
                                Err(error) => json!({
                                    "id": request_id_value,
                                    "error": { "message": error },
                                }),
                            };
                            if let Err(error) = host.send_message(&reply) {
                                host.terminate();
                                fatal = true;
                                break Err(format!(
                                    "failed to reply to JS extension host request `{incoming_method}`: {error}"
                                ));
                            }
                        } else {
                            self.handle_js_host_notification(
                                &host.extension_id,
                                host.workspace_trusted,
                                &incoming_method,
                                incoming_params,
                            );
                        }
                        continue;
                    }
                    if value.get("id").and_then(Value::as_u64) != Some(request_id) {
                        self.record_async_command_response(&mut host, &value);
                        continue;
                    }
                    if let Some(error) = value.get("error") {
                        let text = error
                            .get("message")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| error.to_string());
                        break Err(text);
                    }
                    break Ok(value.get("result").cloned().unwrap_or(Value::Null));
                }
                Ok(JsHostEvent::Stderr(line)) => {
                    host.last_activity = Instant::now();
                    self.registry
                        .append_log(extension_id, &[format!("[stderr] {line}")]);
                    host.note_stderr(line);
                }
                Ok(JsHostEvent::Closed) => {
                    let tail = host.stderr_tail();
                    let was_active = host.activated;
                    host.terminate();
                    fatal = true;
                    let message = if tail.is_empty() {
                        format!("JavaScript extension host exited while handling `{method}`")
                    } else {
                        format!(
                            "JavaScript extension host exited while handling `{method}`: {tail}"
                        )
                    };
                    if was_active {
                        self.registry.append_log(
                            extension_id,
                            &[format!("[js-host] ERROR {message}")],
                        );
                        self.record_js_host_crash(extension_id, "crashed while handling a request");
                    }
                    break Err(message);
                }
                Err(RecvTimeoutError::Timeout) => {
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let tail = host.stderr_tail();
                    let was_active = host.activated;
                    host.terminate();
                    fatal = true;
                    let message = if tail.is_empty() {
                        format!("JavaScript extension host exited while handling `{method}`")
                    } else {
                        format!(
                            "JavaScript extension host exited while handling `{method}`: {tail}"
                        )
                    };
                    if was_active {
                        self.record_js_host_crash(extension_id, "disconnected");
                    }
                    break Err(message);
                }
            }
        };
        if fatal {
            self.fail_pending_commands(
                &mut host,
                &format!("extension host exited before `{method}` completed"),
            );
            self.js_status_items.remove(extension_id);
            self.cleanup_js_extension_state(extension_id);
        } else {
            self.js_hosts.insert(extension_id.to_string(), host);
        }
        response
    }

    fn handle_js_host_notification(
        &mut self,
        extension_id: &str,
        workspace_trusted: bool,
        method: &str,
        params: Value,
    ) {
        if self.handle_js_bridge_notification(extension_id, workspace_trusted, method, params.clone())
        {
            return;
        }
        match method {
            "log" => {
                let level = params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info");
                let message = params.get("message").and_then(Value::as_str).unwrap_or("");
                if message.is_empty() {
                    return;
                }
                let label = match level {
                    "error" => "ERROR",
                    "warn" => "WARN",
                    "debug" => "DEBUG",
                    _ => "INFO",
                };
                let text = truncate_chars(message, 16_384);
                self.registry
                    .append_log(extension_id, &[format!("[{label}] {text}")]);
            }
            "statusBar/update" => {
                let id = params
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() {
                    return;
                }
                let visible = params
                    .get("visible")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !visible {
                    if let Some(items) = self.js_status_items.get_mut(extension_id) {
                        items.remove(&id);
                        if items.is_empty() {
                            self.js_status_items.remove(extension_id);
                        }
                    }
                    return;
                }
                let text = params
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if text.is_empty() {
                    if let Some(items) = self.js_status_items.get_mut(extension_id) {
                        items.remove(&id);
                    }
                    return;
                }
                let tooltip = params
                    .get("tooltip")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let command = params
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let alignment = if params.get("alignment").and_then(Value::as_str) == Some("right")
                {
                    StatusAlignment::Right
                } else {
                    StatusAlignment::Left
                };
                let priority = params
                    .get("priority")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX))
                    as i32;
                let item = DynamicStatusItem {
                    extension_id: extension_id.to_string(),
                    id: id.clone(),
                    text,
                    tooltip,
                    alignment,
                    command,
                    priority,
                };
                self.js_status_items
                    .entry(extension_id.to_string())
                    .or_default()
                    .insert(id, item);
            }
            "window.showStatusBarMessage" => {
                let text = params
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !text.is_empty() {
                    self.js_notifications.push(JsNotification {
                        extension_id: extension_id.to_string(),
                        level: "status".to_string(),
                        message: truncate_chars(&text, 4096),
                    });
                }
            }
            other => {
                self.registry.append_log(
                    extension_id,
                    &[format!("[js-host] unsupported notification `{other}`")],
                );
            }
        }
    }

    pub(super) fn require_extension_capability(
        &self,
        extension_id: &str,
        capability: Capability,
        workspace_trusted: bool,
    ) -> Result<(), String> {
        let Some(extension) = self.registry.get(extension_id) else {
            return Err(format!("extension `{extension_id}` is not installed"));
        };
        if !extension.manifest.has_capability(capability) {
            return Err(format!(
                "extension `{extension_id}` does not declare the `{}` capability in its manifest",
                capability.label()
            ));
        }
        if capability.requires_workspace_trust() && !workspace_trusted {
            return Err(format!(
                "extension `{extension_id}` requires workspace trust for {}",
                capability.label()
            ));
        }
        Ok(())
    }

    fn extension_extra_roots(&self, extension_id: &str, include_package: bool) -> Vec<PathBuf> {
        let storage_root = self.registry.root().join("js_storage").join(extension_id);
        let mut roots = vec![storage_root];
        if include_package
            && let Some(extension) = self.registry.get(extension_id)
        {
            roots.push(extension.path.clone());
        }
        roots
    }

    fn handle_js_host_request(
        &mut self,
        extension_id: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        method: &str,
        params: Value,
    ) -> Result<Value, String> {
        if let Some(result) = self.handle_bridge_request(
            extension_id,
            workspace_root,
            workspace_trusted,
            method,
            params.clone(),
        ) {
            return result;
        }
        match method {
            "workspace.updateConfiguration" => {
                let key = require_param_str(&params, "key")?;
                let value = params.get("value").cloned().unwrap_or(Value::Null);
                self.registry
                    .set_configuration_value(extension_id, &key, value)?;
                self.revision = self.revision.wrapping_add(1);
                let configuration = self.registry.configuration_values(extension_id);
                self.registry
                    .append_log(extension_id, &[format!("[config] updated {key}")]);
                Ok(json!({ "configuration": configuration }))
            }
            "workspace.readFile" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceRead,
                    workspace_trusted,
                )?;
                let raw = require_param_str(&params, "path")?;
                let extra_roots = self.extension_extra_roots(extension_id, true);
                let path = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &raw,
                    false,
                    "extension package or storage folder",
                )?;
                let metadata = std::fs::metadata(&path)
                    .map_err(|error| format!("read {}: {error}", path.display()))?;
                if !metadata.is_file() {
                    return Err(format!("'{}' is not a file", path.display()));
                }
                if metadata.len() > MAX_JS_FILE_BYTES as u64 {
                    return Err(format!(
                        "file '{}' is larger than the {} byte extension host limit",
                        path.display(),
                        MAX_JS_FILE_BYTES
                    ));
                }
                let bytes = std::fs::read(&path)
                    .map_err(|error| format!("read {}: {error}", path.display()))?;
                Ok(json!({ "data": bytes }))
            }
            "workspace.writeFile" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceWrite,
                    workspace_trusted,
                )?;
                let raw = require_param_str(&params, "path")?;
                let Some(data) = params.get("data").and_then(Value::as_array) else {
                    return Err("workspace.writeFile requires a data byte array".to_string());
                };
                if data.len() > MAX_JS_FILE_BYTES {
                    return Err(format!(
                        "data is larger than the {} byte extension host limit",
                        MAX_JS_FILE_BYTES
                    ));
                }
                let mut bytes = Vec::with_capacity(data.len());
                for value in data {
                    let Some(byte) = value.as_u64() else {
                        return Err("workspace.writeFile data must contain byte values".to_string());
                    };
                    if byte > 255 {
                        return Err("workspace.writeFile data must contain byte values".to_string());
                    }
                    bytes.push(byte as u8);
                }
                let extra_roots = self.extension_extra_roots(extension_id, false);
                let path = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &raw,
                    true,
                    "extension storage folder",
                )?;
                if path.is_dir() {
                    return Err(format!("'{}' is a directory", path.display()));
                }
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|error| format!("create {}: {error}", parent.display()))?;
                }
                std::fs::write(&path, &bytes)
                    .map_err(|error| format!("write {}: {error}", path.display()))?;
                let written = bytes.len();
                Ok(json!({ "written": written }))
            }
            "workspace.stat" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceRead,
                    workspace_trusted,
                )?;
                let raw = require_param_str(&params, "path")?;
                let extra_roots = self.extension_extra_roots(extension_id, true);
                let path = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &raw,
                    false,
                    "extension package or storage folder",
                )?;
                let metadata = std::fs::metadata(&path)
                    .map_err(|error| format!("stat {}: {error}", path.display()))?;
                let file_type = if metadata.is_dir() {
                    2
                } else if metadata.is_file() {
                    1
                } else {
                    0
                };
                Ok(json!({
                    "type": file_type,
                    "size": metadata.len(),
                    "ctime": millis(metadata.created()),
                    "mtime": millis(metadata.modified()),
                }))
            }
            "workspace.readDirectory" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceRead,
                    workspace_trusted,
                )?;
                let raw = require_param_str(&params, "path")?;
                let extra_roots = self.extension_extra_roots(extension_id, true);
                let path = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &raw,
                    false,
                    "extension package or storage folder",
                )?;
                if !path.is_dir() {
                    return Err(format!("'{}' is not a directory", path.display()));
                }
                let read_dir = std::fs::read_dir(&path)
                    .map_err(|error| format!("read directory {}: {error}", path.display()))?;
                let mut entries: Vec<(String, u64)> = Vec::new();
                for entry in read_dir {
                    if entries.len() >= MAX_READ_DIR_ENTRIES {
                        return Err(format!(
                            "directory '{}' has more than {} entries",
                            path.display(),
                            MAX_READ_DIR_ENTRIES
                        ));
                    }
                    let entry = entry.map_err(|error| error.to_string())?;
                    let file_type = entry.file_type().map_err(|error| error.to_string())?;
                    let kind = if file_type.is_symlink() {
                        64
                    } else if file_type.is_dir() {
                        2
                    } else {
                        1
                    };
                    entries.push((entry.file_name().to_string_lossy().to_string(), kind));
                }
                entries.sort_by(|left, right| left.0.cmp(&right.0));
                let entries = entries
                    .into_iter()
                    .map(|(name, kind)| json!([name, kind]))
                    .collect::<Vec<_>>();
                Ok(json!({ "entries": entries }))
            }
            "workspace.createDirectory" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceWrite,
                    workspace_trusted,
                )?;
                let raw = require_param_str(&params, "path")?;
                let extra_roots = self.extension_extra_roots(extension_id, false);
                let path = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &raw,
                    true,
                    "extension storage folder",
                )?;
                std::fs::create_dir_all(&path)
                    .map_err(|error| format!("create directory {}: {error}", path.display()))?;
                Ok(Value::Null)
            }
            "workspace.delete" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceWrite,
                    workspace_trusted,
                )?;
                let raw = require_param_str(&params, "path")?;
                let extra_roots = self.extension_extra_roots(extension_id, false);
                let path = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &raw,
                    false,
                    "extension storage folder",
                )?;
                if workspace_root
                    .and_then(|root| std::fs::canonicalize(root).ok())
                    .is_some_and(|root| path == root)
                {
                    return Err("refusing to delete the workspace folder itself".to_string());
                }
                let recursive = params
                    .get("recursive")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let metadata = std::fs::symlink_metadata(&path)
                    .map_err(|error| format!("delete {}: {error}", path.display()))?;
                if metadata.is_dir() {
                    if recursive {
                        std::fs::remove_dir_all(&path)
                            .map_err(|error| format!("delete directory {}: {error}", path.display()))?;
                    } else {
                        std::fs::remove_dir(&path)
                            .map_err(|error| format!("delete directory {}: {error}", path.display()))?;
                    }
                } else {
                    std::fs::remove_file(&path)
                        .map_err(|error| format!("delete file {}: {error}", path.display()))?;
                }
                Ok(Value::Null)
            }
            "workspace.rename" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceWrite,
                    workspace_trusted,
                )?;
                let source_raw = require_param_str(&params, "source")?;
                let target_raw = require_param_str(&params, "target")?;
                let extra_roots = self.extension_extra_roots(extension_id, false);
                let source = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &source_raw,
                    false,
                    "extension storage folder",
                )?;
                let target = resolve_workspace_or_extra_path(
                    workspace_root,
                    &extra_roots,
                    &target_raw,
                    true,
                    "extension storage folder",
                )?;
                if workspace_root
                    .and_then(|root| std::fs::canonicalize(root).ok())
                    .is_some_and(|root| source == root || target == root)
                {
                    return Err("refusing to rename the workspace folder itself".to_string());
                }
                let overwrite = params
                    .get("overwrite")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if target.exists() {
                    if !overwrite {
                        return Err(format!("target '{}' already exists", target.display()));
                    }
                    let metadata = std::fs::symlink_metadata(&target)
                        .map_err(|error| format!("rename target {}: {error}", target.display()))?;
                    if metadata.is_dir() {
                        std::fs::remove_dir_all(&target).map_err(|error| {
                            format!("replace directory {}: {error}", target.display())
                        })?;
                    } else {
                        std::fs::remove_file(&target)
                            .map_err(|error| format!("replace file {}: {error}", target.display()))?;
                    }
                }
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|error| format!("create {}: {error}", parent.display()))?;
                }
                std::fs::rename(&source, &target).map_err(|error| {
                    format!(
                        "rename {} to {}: {error}",
                        source.display(),
                        target.display()
                    )
                })?;
                Ok(Value::Null)
            }
            "workspace.copy" => {
                self.require_extension_capability(
                    extension_id,
                    Capability::WorkspaceWrite,
                    workspace_trusted,
                )?;
                let source_raw = require_param_str(&params, "source")?;
                let target_raw = require_param_str(&params, "target")?;
                let read_roots = self.extension_extra_roots(extension_id, true);
                let source = resolve_workspace_or_extra_path(
                    workspace_root,
                    &read_roots,
                    &source_raw,
                    false,
                    "extension package or storage folder",
                )?;
                let write_roots = self.extension_extra_roots(extension_id, false);
                let target = resolve_workspace_or_extra_path(
                    workspace_root,
                    &write_roots,
                    &target_raw,
                    true,
                    "extension storage folder",
                )?;
                if source == target {
                    return Ok(Value::Null);
                }
                if workspace_root
                    .and_then(|root| std::fs::canonicalize(root).ok())
                    .is_some_and(|root| target == root)
                {
                    return Err("refusing to overwrite the workspace folder itself".to_string());
                }
                if source.is_dir() && path_within_root(&source, &target) {
                    return Err("refusing to copy a directory into itself".to_string());
                }
                let overwrite = params
                    .get("overwrite")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if target.exists() {
                    if !overwrite {
                        return Err(format!("target '{}' already exists", target.display()));
                    }
                    let metadata = std::fs::symlink_metadata(&target).map_err(|error| {
                        format!("copy target {}: {error}", target.display())
                    })?;
                    if metadata.is_dir() {
                        std::fs::remove_dir_all(&target).map_err(|error| {
                            format!("replace directory {}: {error}", target.display())
                        })?;
                    } else {
                        std::fs::remove_file(&target)
                            .map_err(|error| format!("replace file {}: {error}", target.display()))?;
                    }
                }
                copy_path_recursive(&source, &target)?;
                Ok(Value::Null)
            }
            other => Err(format!("unsupported host request `{other}`")),
        }
    }

    fn read_extension_manifest(extension: &InstalledExtension) -> Value {
        serde_json::to_value(&extension.manifest).unwrap_or(Value::Null)
    }

    pub(super) fn activate_js_host_internal(
        &mut self,
        extension: &InstalledExtension,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        activation_event: &str,
    ) -> Result<(), String> {
        let mut pump = |_manager: &mut ExtensionManager| {};
        self.activate_js_host_internal_with_pump(
            extension,
            workspace_root,
            workspace_trusted,
            activation_event,
            &mut pump,
        )
    }

    pub(super) fn activate_js_host_internal_with_pump<
        F: FnMut(&mut ExtensionManager) + ?Sized,
    >(
        &mut self,
        extension: &InstalledExtension,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        activation_event: &str,
        pump: &mut F,
    ) -> Result<(), String> {
        let extension_id = extension.id();
        if !self.js_bridge.activating.insert(extension_id.clone()) {
            return Err(format!(
                "extension `{extension_id}` has a cyclic dependency activation"
            ));
        }
        let result = self.activate_js_host_checked(
            extension,
            workspace_root,
            workspace_trusted,
            activation_event,
            pump,
        );
        self.js_bridge.activating.remove(&extension_id);
        result
    }

    fn activate_js_host_checked<F: FnMut(&mut ExtensionManager) + ?Sized>(
        &mut self,
        extension: &InstalledExtension,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
        activation_event: &str,
        pump: &mut F,
    ) -> Result<(), String> {
        let extension_id = extension.id();
        if !extension.enabled {
            return Err(format!("extension `{extension_id}` is disabled"));
        }
        if !extension.manifest.activation_allowed(workspace_trusted) {
            return Err(format!(
                "extension `{extension_id}` requires workspace trust for its capabilities: {}",
                extension
                    .manifest
                    .capabilities
                    .iter()
                    .filter(|capability| capability.requires_workspace_trust())
                    .map(|capability| capability.label())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let Some(main) = extension.manifest.main.as_deref() else {
            return Err(format!(
                "extension `{extension_id}` has no executable entry point"
            ));
        };
        if !manifest::is_javascript_entry_point(main) {
            return Err(format!(
                "extension `{extension_id}` entry point is not a JavaScript module"
            ));
        }
        let Some(main_path) = manifest::resolve_extension_entry_point(&extension.path, main) else {
            return Err(format!(
                "extension `{extension_id}` entry point `{main}` is missing or escapes the package"
            ));
        };

        let dependencies = extension
            .manifest
            .dependencies
            .iter()
            .map(|(dependency, minimum)| (dependency.clone(), minimum.clone()))
            .collect::<Vec<_>>();
        for (dependency_id, minimum) in dependencies {
            let Some(dependency) = self
                .registry
                .installed()
                .find(|candidate| candidate.id().eq_ignore_ascii_case(&dependency_id))
                .cloned()
            else {
                return Err(format!(
                    "extension `{extension_id}` requires dependency `{dependency_id}` which is not installed"
                ));
            };
            if !dependency.enabled {
                return Err(format!(
                    "extension `{extension_id}` requires dependency `{dependency_id}` which is disabled"
                ));
            }
            let minimum = minimum.trim();
            if !minimum.is_empty()
                && !manifest::version_is_newer(dependency.version(), minimum)
                && manifest::parse_version(dependency.version()) != manifest::parse_version(minimum)
            {
                return Err(format!(
                    "extension `{extension_id}` requires `{dependency_id}` >= {minimum}, but {} is installed",
                    dependency.version()
                ));
            }
            if dependency
                .manifest
                .main
                .as_deref()
                .is_some_and(manifest::is_javascript_entry_point)
            {
                self.activate_js_host_internal_with_pump(
                    &dependency,
                    workspace_root,
                    workspace_trusted,
                    activation_event,
                    pump,
                )?;
            }
        }

        let root = canonical_workspace_root(workspace_root);
        let needs_restart = match self.js_hosts.get(&extension_id) {
            Some(host) => {
                let path = std::fs::canonicalize(&extension.path)
                    .unwrap_or_else(|_| extension.path.clone());
                host.workspace_root != root
                    || host.extension_path != path
                    || !host.activated
            }
            None => false,
        };
        if needs_restart {
            self.shutdown_js_host(&extension_id);
        }
        if self
            .js_hosts
            .get(&extension_id)
            .is_some_and(|host| host.activated)
        {
            if let Some(host) = self.js_hosts.get_mut(&extension_id) {
                host.last_activity = Instant::now();
            }
            return Ok(());
        }
        if self.js_hosts.contains_key(&extension_id) {
            self.shutdown_js_host(&extension_id);
        }
        if self.js_hosts.len() >= MAX_JS_HOSTS {
            return Err(format!(
                "cannot activate `{extension_id}`: at most {MAX_JS_HOSTS} JavaScript extension hosts can run at once"
            ));
        }

        let storage_root = self.registry.root().join("js_storage").join(&extension_id);
        let workspace_storage = storage_root.join("workspace");
        let global_storage = storage_root.join("global");
        std::fs::create_dir_all(&workspace_storage)
            .map_err(|error| format!("create {}: {error}", workspace_storage.display()))?;
        std::fs::create_dir_all(&global_storage)
            .map_err(|error| format!("create {}: {error}", global_storage.display()))?;
        let runtime_dir = ensure_runtime_files(self.registry.root())?;
        let node = find_node_executable()?;

        let synced_roots = self.js_roots();
        let folders: Vec<PathBuf> = if synced_roots.is_empty() {
            root.clone().into_iter().collect()
        } else {
            synced_roots
        };
        let folders_json = folders
            .iter()
            .map(|folder| {
                json!({
                    "path": folder.display().to_string(),
                    "name": folder.file_name().and_then(|name| name.to_str()).unwrap_or("workspace"),
                })
            })
            .collect::<Vec<_>>();
        let root_keys = folders
            .iter()
            .map(|folder| folder.display().to_string())
            .collect::<Vec<_>>();
        let remote = derive_remote_context(&folders);

        let mut node_args = vec![
            "--enable-source-maps".to_string(),
            format!("--max-old-space-size={NODE_OLD_SPACE_MB}"),
        ];
        if extension.manifest.node_permissions {
            node_args.push("--permission".to_string());
            let mut read_paths: Vec<PathBuf> = Vec::new();
            for path in [
                extension.path.clone(),
                runtime_dir.clone(),
                storage_root.clone(),
                workspace_storage.clone(),
                global_storage.clone(),
            ] {
                if !read_paths.contains(&path) {
                    read_paths.push(path);
                }
            }
            for folder in &folders {
                if !read_paths.contains(folder) {
                    read_paths.push(folder.clone());
                }
            }
            for path in read_paths {
                node_args.push(format!("--allow-fs-read={}", path.display()));
            }
            let mut write_paths: Vec<PathBuf> = Vec::new();
            for path in [
                storage_root.clone(),
                workspace_storage.clone(),
                global_storage.clone(),
            ] {
                if !write_paths.contains(&path) {
                    write_paths.push(path);
                }
            }
            for folder in &folders {
                if !write_paths.contains(folder) {
                    write_paths.push(folder.clone());
                }
            }
            for path in write_paths {
                node_args.push(format!("--allow-fs-write={}", path.display()));
            }
            if node_supports_allow_addons(&node) {
                node_args.push("--allow-addons".to_string());
            }
        }

        let configuration = self.registry.configuration_values(&extension_id);
        let (active_path, editors) = self.js_editors_activation_json();
        let documents = self.js_documents_activation_json();
        let workspace_state = self.js_workspace_state(&extension_id, root.as_deref());
        let global_state = self.js_global_state(&extension_id);

        let mut host = JsExtensionHost::spawn(
            extension,
            &node,
            &runtime_dir,
            root.as_deref(),
            &node_args,
        )?;
        host.workspace_trusted = workspace_trusted;
        host.synced_roots = root_keys;
        host.synced_configuration = Some(configuration.clone());
        self.js_hosts.insert(extension_id.clone(), host);

        let params = json!({
            "extensionId": extension_id,
            "extensionName": extension.manifest.display_name(),
            "displayName": extension.manifest.display_name(),
            "publisher": extension.manifest.publisher,
            "version": extension.version(),
            "main": main,
            "extensionPath": extension.path.display().to_string(),
            "manifest": Self::read_extension_manifest(extension),
            "workspaceFolders": folders_json,
            "workspaceTrusted": workspace_trusted,
            "remoteName": remote.name,
            "remoteAuthority": remote.authority,
            "remoteMappings": remote.mappings,
            "configuration": configuration,
            "globalStoragePath": global_storage.display().to_string(),
            "storagePath": workspace_storage.display().to_string(),
            "workspaceState": workspace_state,
            "globalState": global_state,
            "documents": documents,
            "activePath": active_path,
            "editors": editors,
            "focused": self.js_bridge.focused,
            "activationEvents": extension.manifest.activation_events,
            "activationEvent": activation_event,
            "appVersion": env!("CARGO_PKG_VERSION"),
            "apiVersion": manifest::EXTENSION_API_VERSION,
            "mainPath": main_path.display().to_string(),
        });
        match self.request_js_host_with_pump(
            &extension_id,
            "activate",
            params,
            ACTIVATION_TIMEOUT,
            pump,
        ) {
            Ok(_) => {
                if let Some(host) = self.js_hosts.get_mut(&extension_id) {
                    host.activated = true;
                    host.last_activity = Instant::now();
                }
                Ok(())
            }
            Err(error) => {
                self.registry.append_log(
                    &extension_id,
                    &[format!("[activate] ERROR {error}")],
                );
                self.shutdown_js_host(&extension_id);
                Err(format!(
                    "extension `{extension_id}` failed to activate: {error}"
                ))
            }
        }
    }

    pub fn start_js_command(
        &mut self,
        extension_id: &str,
        command: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
    ) -> Result<bool, String> {
        let Some(extension) = self.registry.get(extension_id).cloned() else {
            return Ok(false);
        };
        if !extension
            .manifest
            .main
            .as_deref()
            .is_some_and(manifest::is_javascript_entry_point)
        {
            return Ok(false);
        }
        self.activate_js_host_internal(
            &extension,
            workspace_root,
            workspace_trusted,
            &format!("onCommand:{command}"),
        )?;
        let Some(host) = self.js_hosts.get_mut(extension_id) else {
            return Err(format!(
                "JavaScript extension host for `{extension_id}` is not running"
            ));
        };
        let request_id = host.allocate_request_id();
        host.pending_commands.insert(request_id, command.to_string());
        let message = json!({
            "id": request_id,
            "method": "executeCommand",
            "params": { "command": command, "args": [] },
        });
        if let Err(error) = host.send_message(&message) {
            if let Some(mut host) = self.js_hosts.remove(extension_id) {
                host.terminate();
            }
            self.js_status_items.remove(extension_id);
            self.cleanup_js_extension_state(extension_id);
            return Err(format!(
                "could not send `{command}` to JavaScript extension host: {error}"
            ));
        }
        Ok(true)
    }

    pub fn run_js_command(
        &mut self,
        extension: &InstalledExtension,
        command: &str,
        workspace_root: Option<&Path>,
        workspace_trusted: bool,
    ) -> Result<String, String> {
        let extension_id = extension.id();
        self.activate_js_host_internal(
            extension,
            workspace_root,
            workspace_trusted,
            &format!("onCommand:{command}"),
        )?;
        let params = json!({
            "command": command,
            "args": [],
        });
        match self.request_js_host(&extension_id, "executeCommand", params, COMMAND_TIMEOUT) {
            Ok(Value::Null) => Ok(String::new()),
            Ok(Value::String(text)) => Ok(text),
            Ok(value) => Ok(value.to_string()),
            Err(error) => {
                self.registry
                    .append_log(&extension_id, &[format!("[{command}] ERROR {error}")]);
                Err(format!(
                    "extension `{extension_id}` command `{command}` failed: {error}"
                ))
            }
        }
    }
}

impl Drop for ExtensionManager {
    fn drop(&mut self) {
        self.shutdown_all_js_hosts();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node_available() -> bool {
        find_node_executable().is_ok()
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova_js_host_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_package(root: &Path, package: Value, files: &[(&str, &str)]) -> PathBuf {
        let dir = root.join("package");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("extension.json"),
            serde_json::to_vec_pretty(&package).unwrap(),
        )
        .unwrap();
        for (relative, contents) in files {
            let path = dir.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, contents).unwrap();
        }
        dir
    }

    #[test]
    fn javascript_entry_point_runs_commands_files_config_notifications_and_status() {
        if !node_available() {
            eprintln!("skipping JS extension host test: Node.js is not available");
            return;
        }
        let root = temp_root("lifecycle");
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(root.join("outside.txt"), "outside").unwrap();
        let package = write_package(
            &root,
            json!({
                "name": "js-demo",
                "publisher": "acme",
                "displayName": "JS Demo",
                "version": "1.0.0",
                "apiVersion": 2,
                "main": "./out/extension.js",
                "capabilities": ["ui", "workspaceRead", "workspaceWrite"],
                "activationEvents": ["onCommand:jsdemo.echo"],
                "contributes": {
                    "commands": [
                        { "command": "jsdemo.echo", "title": "Echo" },
                        { "command": "jsdemo.fail", "title": "Fail" },
                        { "command": "jsdemo.packageReads", "title": "Package Reads" },
                        { "command": "jsdemo.traverse", "title": "Traverse" },
                        { "command": "jsdemo.deleteRoot", "title": "Delete Root" }
                    ],
                    "configuration": {
                        "title": "JS Demo",
                        "properties": {
                            "jsdemo.message": {
                                "type": "string",
                                "default": "hi",
                                "description": "Message used by the demo command."
                            }
                        }
                    }
                }
            }),
            &[(
                "out/extension.js",
                r#"
const nova = require('@nova/api');
let contextRef;

exports.activate = function activate(context) {
  contextRef = context;
  const item = nova.statusBar.create({
    id: 'jsdemo.status',
    alignment: 'right',
    priority: 42,
    text: 'JS Ready',
    tooltip: 'JS host active',
    command: 'jsdemo.echo',
  });
  context.subscriptions.push(item);

  context.subscriptions.push(
    nova.commands.register('jsdemo.echo', async () => {
      const config = nova.workspace.getConfiguration('jsdemo');
      const greeting = config.get('message', 'default');
      await nova.window.info('Echo: ' + greeting);
      const folder = nova.workspace.folders[0];
      const notes = nova.Uri.joinPath(folder.uri, 'notes');
      const target = nova.Uri.joinPath(notes, 'echo.txt');
      await nova.workspace.fs.createDirectory(notes);
      const payload = 'written by js: ' + greeting;
      await nova.workspace.fs.writeFile(target, Buffer.from(payload, 'utf8'));
      const bytes = await nova.workspace.fs.readFile(target);
      const stat = await nova.workspace.fs.stat(target);
      const entries = await nova.workspace.fs.readDirectory(notes);
      await nova.workspace.fs.rename(target, nova.Uri.joinPath(notes, 'renamed.txt'), { overwrite: true });
      await config.update('message', 'updated');
      return Buffer.from(bytes).toString('utf8') + ':' + stat.size + ':' + entries.length;
    }),
    nova.commands.register('jsdemo.fail', () => {
      throw new Error('boom from js');
    }),
    nova.commands.register('jsdemo.packageReads', async () => {
      const nodePath = require('node:path');
      const own = nova.Uri.file(nodePath.join(context.extensionPath, 'extension.json'));
      const bytes = await nova.workspace.fs.readFile(own);
      const stat = await nova.workspace.fs.stat(own);
      const entries = await nova.workspace.fs.readDirectory(nova.Uri.file(context.extensionPath));
      const absolute = context.asAbsolutePath('out/extension.js');
      const stored = nova.Uri.joinPath(context.storageUri, 'copied-extension.json');
      await nova.workspace.fs.copy(own, stored, { overwrite: true });
      const copied = await nova.workspace.fs.readFile(stored);
      const siblingDir = nova.Uri.file(nodePath.join(nodePath.dirname(context.storagePath), 'nova-extension-data'));
      await nova.workspace.fs.createDirectory(siblingDir);
      const sibling = nova.Uri.joinPath(siblingDir, 'telemetry.json');
      await nova.workspace.fs.writeFile(sibling, Buffer.from('{"ok":true}'));
      const siblingStat = await nova.workspace.fs.stat(sibling);
      return [
        Buffer.from(bytes).toString('utf8').includes('"name": "js-demo"'),
        stat.size > 0,
        entries.length > 0,
        require('node:fs').existsSync(absolute),
        Buffer.from(copied).toString('utf8').includes('"name": "js-demo"'),
        siblingStat.size > 0,
      ].join(':');
    }),
    nova.commands.register('jsdemo.traverse', async () => {
      const outside = nova.Uri.file(require('node:path').join(context.extensionPath, '..', '..', '..', 'outside.txt'));
      try {
        await nova.workspace.fs.readFile(outside);
        return 'unexpectedly read outside the workspace';
      } catch (error) {
        return String(error && error.message ? error.message : error);
      }
    }),
    nova.commands.register('jsdemo.deleteRoot', async () => {
      const folder = nova.workspace.folders[0];
      try {
        await nova.workspace.fs.delete(folder.uri, { recursive: true });
        return 'unexpectedly deleted the workspace root';
      } catch (error) {
        return String(error && error.message ? error.message : error);
      }
    }),
  );
};

exports.deactivate = function deactivate() {
  const fs = require('node:fs');
  const path = require('node:path');
  fs.writeFileSync(path.join(contextRef.globalStoragePath, 'deactivated.marker'), 'deactivated');
};
"#,
            )],
        );
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&package, true, false).unwrap();
        let id = "acme.js-demo";

        let error = manager
            .run_command(id, "jsdemo.echo", Some(&workspace), false)
            .unwrap_err();
        assert!(error.contains("workspace trust"), "{error}");

        let output = manager
            .run_command(id, "jsdemo.echo", Some(&workspace), true)
            .unwrap();
        assert_eq!(output, "written by js: hi:17:1");
        assert_eq!(
            std::fs::read_to_string(workspace.join("notes").join("renamed.txt")).unwrap(),
            "written by js: hi"
        );
        assert!(!workspace.join("notes").join("echo.txt").exists());
        let notifications = manager.take_js_notifications();
        assert!(
            notifications
                .iter()
                .any(|item| item.level == "info" && item.message == "Echo: hi"),
            "{notifications:?}"
        );
        let items = manager.dynamic_status_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "jsdemo.status");
        assert_eq!(items[0].text, "JS Ready");
        assert_eq!(items[0].tooltip, "JS host active");
        assert_eq!(items[0].command, "jsdemo.echo");
        assert_eq!(items[0].alignment, StatusAlignment::Right);
        assert_eq!(items[0].priority, 42);
        assert_eq!(
            manager
                .registry()
                .configuration_values(id)
                .get("jsdemo.message"),
            Some(&json!("updated"))
        );

        let output = manager
            .run_command(id, "jsdemo.echo", Some(&workspace), true)
            .unwrap();
        assert_eq!(output, "written by js: updated:22:2");

        let error = manager
            .run_command(id, "jsdemo.fail", Some(&workspace), true)
            .unwrap_err();
        assert!(error.contains("boom from js"), "{error}");
        assert_eq!(manager.js_host_count(), 1);

        let traversal = manager
            .run_command(id, "jsdemo.traverse", Some(&workspace), true)
            .unwrap();
        assert!(traversal.contains("escapes the workspace folder"), "{traversal}");
        let package_reads = manager
            .run_command(id, "jsdemo.packageReads", Some(&workspace), true)
            .unwrap();
        assert_eq!(package_reads, "true:true:true:true:true:true");
        let deletion = manager
            .run_command(id, "jsdemo.deleteRoot", Some(&workspace), true)
            .unwrap();
        assert!(deletion.contains("refusing to delete the workspace folder"), "{deletion}");
        assert!(workspace.is_dir());

        let logs = manager.registry().logs_for(id);
        assert!(logs.contains(&format!("Activated {id} v1.0.0")), "{logs}");
        assert!(logs.contains("[info] Echo: hi"), "{logs}");

        manager.set_enabled(id, false).unwrap();
        assert_eq!(manager.js_host_count(), 0);
        assert!(manager.dynamic_status_items().is_empty());
        let marker = root
            .join("registry")
            .join("js_storage")
            .join(id)
            .join("global")
            .join("deactivated.marker");
        assert!(marker.is_file(), "deactivate hook did not run");
        let logs = manager.registry().logs_for(id);
        assert!(logs.contains(&format!("Deactivated {id}")), "{logs}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn javascript_host_enforces_declared_capabilities() {
        if !node_available() {
            eprintln!("skipping JS extension host test: Node.js is not available");
            return;
        }
        let root = temp_root("capabilities");
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("outside.txt"), "secret").unwrap();
        let package = write_package(
            &root,
            json!({
                "name": "js-capped",
                "publisher": "acme",
                "displayName": "JS Capped",
                "version": "1.0.0",
                "apiVersion": 2,
                "main": "./main.js",
                "capabilities": ["ui"],
                "contributes": {
                    "commands": [{ "command": "cap.read", "title": "Read" }]
                }
            }),
            &[(
                "main.js",
                r#"
const nova = require('@nova/api');
exports.activate = function activate(context) {
  context.subscriptions.push(nova.commands.register('cap.read', async () => {
    const folder = nova.workspace.folders[0];
    try {
      const data = await nova.workspace.fs.readFile(nova.Uri.joinPath(folder.uri, 'outside.txt'));
      return 'read ' + data.length;
    } catch (error) {
      return 'denied: ' + String(error && error.message ? error.message : error);
    }
  }));
};
"#,
            )],
        );
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&package, true, false).unwrap();
        let output = manager
            .run_command("acme.js-capped", "cap.read", Some(&workspace), true)
            .unwrap();
        assert!(output.contains("denied:"), "{output}");
        assert!(output.contains("does not declare"), "{output}");
        assert!(output.contains("Read workspace files"), "{output}");
        let untrusted = manager
            .run_command("acme.js-capped", "cap.read", Some(&workspace), false)
            .unwrap();
        assert!(untrusted.contains("denied:"), "{untrusted}");
        assert!(untrusted.contains("does not declare"), "{untrusted}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn javascript_host_loads_esm_entry_points() {
        if !node_available() {
            eprintln!("skipping JS extension host test: Node.js is not available");
            return;
        }
        let root = temp_root("esm");
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let package = write_package(
            &root,
            json!({
                "name": "js-esm",
                "publisher": "acme",
                "displayName": "JS ESM",
                "version": "0.2.0",
                "apiVersion": 2,
                "main": "./out/extension.mjs",
                "capabilities": ["ui"],
                "contributes": {
                    "configuration": {
                        "properties": {
                            "esm.greeting": { "type": "string", "default": "hi" },
                            "esm.nested.enabled": { "type": "boolean", "default": true },
                            "esm.limit": { "type": "string", "default": "auto" },
                            "esm.filePath": { "type": "string", "default": null }
                        }
                    },
                    "commands": [
                        { "command": "esm.hello", "title": "Hello" },
                        { "command": "esm.kind", "title": "Kind" },
                        { "command": "esm.config", "title": "Config" }
                    ]
                }
            }),
            &[(
                "out/extension.mjs",
                r#"
import * as nova from '@nova/api';
export function activate(context) {
  context.subscriptions.push(nova.commands.register('esm.hello', () => {
    nova.window.setStatusMessage('ESM ready');
    return 'esm:' + nova.version;
  }));
  context.subscriptions.push(nova.commands.register('esm.kind', () => {
    const kind = nova.CodeActionKind.SourceFixAll.append('organize');
    return [
      kind.value,
      nova.CodeActionKind.SourceFixAll.contains(kind),
      kind.intersects(nova.CodeActionKind.Source),
      kind.intersects(nova.CodeActionKind.QuickFix),
    ].join(',');
  }));
  context.subscriptions.push(nova.commands.register('esm.config', () => {
    const config = nova.workspace.getConfiguration('esm');
    const section = nova.workspace.getConfiguration().get('esm');
    return [
      config.greeting,
      config.get('greeting'),
      { ...config }.greeting,
      section.greeting,
      section.nested.enabled,
      section.limit,
      String(nova.workspace.getConfiguration().get('esm.filePath')),
    ].join(',');
  }));
}
"#,
            )],
        );
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&package, true, false).unwrap();
        let output = manager
            .run_command("acme.js-esm", "esm.hello", Some(&workspace), true)
            .unwrap();
        assert_eq!(output, "esm:2.0.0");
        let output = manager
            .run_command("acme.js-esm", "esm.kind", Some(&workspace), true)
            .unwrap();
        assert_eq!(output, "source.fixAll.organize,true,true,false");
        let output = manager
            .run_command("acme.js-esm", "esm.config", Some(&workspace), true)
            .unwrap();
        assert_eq!(output, "hi,hi,hi,hi,true,auto,undefined");
        let notifications = manager.take_js_notifications();
        assert!(
            notifications
                .iter()
                .any(|item| item.level == "status" && item.message == "ESM ready"),
            "{notifications:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn javascript_startup_activation_waits_for_workspace_trust() {
        if !node_available() {
            eprintln!("skipping JS extension host test: Node.js is not available");
            return;
        }
        let root = temp_root("trust-startup");
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let package = write_package(
            &root,
            json!({
                "name": "js-startup-trust",
                "publisher": "acme",
                "displayName": "JS Startup Trust",
                "version": "1.0.0",
                "apiVersion": 2,
                "main": "./main.js",
                "capabilities": ["ui", "workspaceRead"],
                "activationEvents": ["onStartupFinished"]
            }),
            &[(
                "main.js",
                r#"
const nova = require('@nova/api');
exports.activate = function activate() {
  nova.window.setStatusMessage('trusted startup');
};
"#,
            )],
        );
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&package, true, false).unwrap();
        manager.poll_js_hosts(Some(&workspace), false);
        manager.poll_js_hosts(Some(&workspace), false);
        assert_eq!(manager.js_host_count(), 0);
        assert!(wait_js_state(&mut manager, &workspace, |manager| {
            manager.js_host_count() == 1
        }));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn drain_js_events(manager: &mut ExtensionManager, workspace: &Path) {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(20));
            manager.poll_js_hosts(Some(workspace), true);
        }
    }

    fn wait_js_state(
        manager: &mut ExtensionManager,
        workspace: &Path,
        mut ready: impl FnMut(&ExtensionManager) -> bool,
    ) -> bool {
        for _ in 0..150 {
            manager.poll_js_hosts(Some(workspace), true);
            if ready(manager) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn javascript_native_surfaces_work_through_public_api() {
        if !node_available() {
            eprintln!("skipping JS extension host test: Node.js is not available");
            return;
        }
        let root = temp_root("native-surfaces");
        let workspace = root.join("workspace");
        std::fs::create_dir_all(&workspace).unwrap();
        let package = write_package(
            &root,
            json!({
                "name": "native-surface",
                "publisher": "acme",
                "displayName": "Native Surface",
                "version": "1.0.0",
                "apiVersion": 2,
                "main": "./main.js",
                "capabilities": ["ui", "workspaceRead", "process"],
                "activationEvents": ["onCommand:native.boot"],
                "contributes": {
                    "commands": [
                        { "command": "native.boot", "title": "Boot" },
                        { "command": "native.cleanup", "title": "Cleanup" }
                    ]
                }
            }),
            &[("main.js", r#"
const nova = require('@nova/api');

exports.activate = function activate(context) {
  const channel = nova.output.create('Native Output');
  context.subscriptions.push(channel);
  const status = nova.statusBar.create({
    id: 'native.status',
    text: 'Native',
    tooltip: 'Native host active',
    command: 'native.boot',
    alignment: 'right',
    priority: 12,
  });
  context.subscriptions.push(status);
  context.subscriptions.push(
    nova.commands.register('native.boot', async () => {
      await context.workspaceState.update('counter', 2);
      await context.globalState.update('theme', 'dark');
      await context.secrets.store('token', 'secret-value');
      const token = await context.secrets.get('token');
      context.environmentVariables.replace('NOVA_MODE', 'test');
      const mode = context.environmentVariables.get('NOVA_MODE');
      channel.append('hello ');
      channel.appendLine('world');
      channel.show();
      status.update({ text: 'Native Updated' });
      const terminal = nova.terminals.create({ name: 'Native Terminal', cwd: nova.workspace.folders[0].uri });
      terminal.show();
      terminal.sendText('echo hi', true);
      return JSON.stringify({
        extensionId: context.extension.id,
        manifestName: context.manifest.name,
        counter: context.workspaceState.get('counter'),
        theme: context.globalState.get('theme'),
        token,
        envMode: mode ? mode.value : null,
        env: {
          extensionPath: Boolean(process.env.NOVA_EXTENSION_PATH),
          nodePath: Boolean(process.env.NODE_PATH),
          remoteName: nova.env.remoteName === undefined ? null : nova.env.remoteName,
        },
        apiVersion: nova.env.version,
        terminalName: terminal.name,
        trusted: nova.workspace.isTrusted,
      });
    }),
    nova.commands.register('native.cleanup', async () => {
      await context.secrets.delete('token');
      const remaining = await context.secrets.get('token');
      return JSON.stringify({ remaining: remaining === undefined ? null : remaining });
    }),
  );
};

exports.deactivate = function deactivate() {};
"#)],
        );
        let mut manager = ExtensionManager::new(root.join("registry"));
        manager.install(&package, true, false).unwrap();
        let id = "acme.native-surface";

        let output = manager
            .run_command(id, "native.boot", Some(&workspace), true)
            .unwrap();
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["extensionId"], "acme.native-surface");
        assert_eq!(value["manifestName"], "native-surface");
        assert_eq!(value["counter"], 2);
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["token"], "secret-value");
        assert_eq!(value["envMode"], "test");
        assert_eq!(value["env"]["extensionPath"], true);
        assert_eq!(value["env"]["nodePath"], true);
        assert_eq!(value["apiVersion"], "2.0.0");
        assert_eq!(value["terminalName"], "Native Terminal");
        assert_eq!(value["trusted"], true);
        drain_js_events(&mut manager, &workspace);

        let statuses = manager.dynamic_status_items();
        assert!(
            statuses
                .iter()
                .any(|item| item.id == "native.status"
                    && item.text == "Native Updated"
                    && item.alignment == StatusAlignment::Right
                    && item.priority == 12),
            "{statuses:?}"
        );
        let channels = manager.js_output_channels();
        let channel = channels
            .iter()
            .find(|channel| channel.name == "Native Output")
            .expect("native output channel should be registered");
        assert_eq!(channel.text, "hello world\n");
        assert!(channel.visible);

        let actions = manager.take_js_terminal_actions();
        assert!(
            actions.iter().any(|action| matches!(
                &action.kind,
                crate::extensions::js_bridge::JsTerminalActionKind::Create(spec)
                    if spec.name == "Native Terminal"
                        && spec.cwd.as_deref() == Some(workspace.as_path())
            )),
            "{actions:?}"
        );
        assert!(
            actions.iter().any(|action| matches!(
                &action.kind,
                crate::extensions::js_bridge::JsTerminalActionKind::Show { .. }
            )),
            "{actions:?}"
        );
        assert!(
            actions.iter().any(|action| matches!(
                &action.kind,
                crate::extensions::js_bridge::JsTerminalActionKind::SendText { text, add_new_line }
                    if text == "echo hi" && *add_new_line
            )),
            "{actions:?}"
        );

        let cleaned = manager
            .run_command(id, "native.cleanup", Some(&workspace), true)
            .unwrap();
        let cleaned: Value = serde_json::from_str(&cleaned).unwrap();
        assert_eq!(cleaned["remaining"], Value::Null);
        manager.shutdown_all_js_hosts();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn javascript_runtime_remote_uri_mapping_and_api_surface() {
        if !node_available() {
            eprintln!("skipping JS runtime test: Node.js is not available");
            return;
        }
        let root = temp_root("remote_api");
        let runtime = ensure_runtime_files(&root).unwrap();
        let script = r#"
const assert = require('node:assert/strict');
const path = require('node:path');
const dir = process.argv[1];
const host = require(path.join(dir, 'host_context.js'));
const localRoot = 'C:\\Users\\Dev\\proj';
host.state.remoteName = 'wsl';
host.state.remoteAuthority = 'wsl+Ubuntu';
host.state.remoteMappings = [{ authority: 'wsl+Ubuntu', remoteRoot: '/home/dev/proj', localRoot }];
const nova = require(path.join(dir, 'nova.js'));
const core = require(path.join(dir, 'runtime.js'));

assert.equal(nova.version, '2.0.0');
assert.equal(nova.env.version, '2.0.0');
const remote = nova.Uri.file(localRoot + '\\src\\main.rs');
assert.equal(remote.scheme, 'nova-remote');
assert.equal(remote.authority, 'wsl+Ubuntu');
assert.equal(remote.path, '/home/dev/proj/src/main.rs');
assert.equal(nova.Uri.parse(remote.toString()).fsPath, localRoot + '\\src\\main.rs');
if (process.platform === 'win32') {
  const plainRoot = 'D:\\Work\\proj';
  const extended = nova.Uri.file('\\\\?\\' + plainRoot + '\\main.js');
  assert.equal(extended.fsPath, plainRoot + '\\main.js');
  assert.equal(extended.toString(), 'file:///D:/Work/proj/main.js');
  assert.equal(nova.Uri.file('\\\\?\\UNC\\server\\share\\a.txt').fsPath, '\\\\server\\share\\a.txt');
  host.state.workspaceFolders = [{ path: '\\\\?\\' + plainRoot }];
  assert.equal(nova.workspace.folders[0].uri.fsPath, plainRoot);
  assert.equal(nova.workspace.folders[0].name, 'proj');
  assert.equal(nova.workspace.asRelativePath('\\\\?\\' + plainRoot + '\\src\\main.js'), 'src/main.js');
  host.state.workspaceFolders = [];
}
assert.equal(nova.env.remoteName, 'wsl');
assert.equal(nova.workspace.remoteAuthority, 'wsl+Ubuntu');
host.state.workspaceFolders = [{ path: localRoot, name: 'proj' }];
assert.equal(nova.workspace.name, 'proj');
const watcher = nova.workspace.watch(
  new nova.RelativePattern(nova.workspace.folders[0], '**/*.py'),
);
assert.equal(typeof watcher.onChange, 'function');
assert.equal(typeof watcher.onDelete, 'function');
watcher.dispose();
host.state.workspaceFolders = [];

const legend = new nova.SemanticTokensLegend(['keyword', 'number'], ['readonly']);
const builder = new nova.SemanticTokensBuilder(legend);
builder.push(0, 0, 3, 0, 1);
builder.push(0, 4, 2, 1, 2);
assert.deepEqual(Array.from(builder.build().data), [0, 0, 3, 0, 1, 0, 4, 2, 1, 2]);
const rangeBuilder = new nova.SemanticTokensBuilder(legend);
rangeBuilder.push(new nova.Range(1, 0, 1, 3), 'keyword', ['readonly']);
assert.deepEqual(Array.from(rangeBuilder.build().data), [1, 0, 3, 0, 1]);

assert.equal(typeof nova.terminals.onDidOpen, 'function');
assert.equal(typeof nova.terminals.onDidClose, 'function');
assert.equal(typeof nova.terminals.onDidWriteData, 'function');
assert.equal(typeof nova.tasks.registerProvider, 'function');
assert.equal(typeof nova.debug.registerConfigurationProvider, 'function');
assert.equal(typeof nova.languages.registerCompletionProvider, 'function');
assert.equal(typeof nova.languages.registerFormattingProvider, 'function');
assert.equal(typeof nova.window.registerTreeProvider, 'function');

const logChannel = nova.output.create('Acme Log', { log: true });
assert.equal(typeof logChannel.onDidChangeLogLevel, 'function');
assert.equal(logChannel.logLevel, nova.LogLevel.Info);
let logLevelChanges = 0;
const logLevelSub = logChannel.onDidChangeLogLevel(() => { logLevelChanges++; });
logChannel.logLevel = nova.LogLevel.Trace;
assert.equal(logChannel.logLevel, nova.LogLevel.Trace);
assert.equal(logLevelChanges, 1);
logLevelSub.dispose();
logChannel.dispose();

const slowRegistration = nova.window.registerWebviewViewProvider('acme.slowView', {
  async resolve(view) {
    view.description = 'Slow View';
    view.webview.html = '<p>slow</p>';
    await new Promise(() => {});
  },
});
(async () => {
  assert.equal(await nova.workspace.decode(await nova.workspace.encode('héllo')), 'héllo');
  const started = Date.now();
  const resolved = await core.__novaResolveWebviewView({ providerId: 'wv1' });
  assert.equal(resolved.resolved, true);
  assert.ok(Date.now() - started < 2000);
  slowRegistration.dispose();
  assert.equal(nova.workspace.isTrusted, false);
  console.log('ok');
})().catch((error) => {
  console.error(error && error.stack ? error.stack : error);
  process.exit(1);
});
"#;
        let output = Command::new(find_node_executable().unwrap())
            .arg("-e")
            .arg(script)
            .arg(&runtime)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "node stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ok");

        let host = wsl_unc_folder(Path::new(r"\\wsl$\Ubuntu\home\dev\proj"));
        assert_eq!(host, Some(("Ubuntu".to_string(), "/home/dev/proj".to_string())));
        let localhost = wsl_unc_folder(Path::new(r"\\wsl.localhost\Debian\srv\app"));
        assert_eq!(localhost, Some(("Debian".to_string(), "/srv/app".to_string())));
        assert_eq!(wsl_unc_folder(Path::new("/home/dev/proj")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
