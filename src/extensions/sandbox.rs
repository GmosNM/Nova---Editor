use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use wasmi::{
    Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
};

use super::manifest::Capability;

pub const MAX_WORKSPACE_READ_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_STATUS_BAR_ITEMS: usize = 64;

#[derive(Debug, Clone)]
pub struct SandboxLimits {
    pub fuel: u64,
    pub memory_bytes: usize,
    pub table_elements: usize,
    pub max_output_bytes: usize,
    pub max_io_bytes: usize,
    pub max_network_bytes: usize,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            fuel: 40_000_000,
            memory_bytes: 16 * 1024 * 1024,
            table_elements: 128,
            max_output_bytes: 512 * 1024,
            max_io_bytes: 2 * 1024 * 1024,
            max_network_bytes: 512 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxError {
    Compile(String),
    Instantiate(String),
    MissingExport(String),
    Trap(String),
    InvalidOutput(String),
}

impl std::fmt::Display for SandboxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Compile(msg) => write!(f, "extension failed to compile: {msg}"),
            Self::Instantiate(msg) => write!(f, "extension failed to start: {msg}"),
            Self::MissingExport(name) => write!(f, "extension does not export `{name}`"),
            Self::Trap(msg) => write!(f, "extension trapped: {msg}"),
            Self::InvalidOutput(msg) => write!(f, "extension returned invalid output: {msg}"),
        }
    }
}

impl std::error::Error for SandboxError {}

#[derive(Debug, Clone)]
pub struct InvocationResult {
    pub output: String,
    pub logs: Vec<String>,
    pub fuel_used: u64,
    pub logs_truncated: bool,
}

#[derive(Debug, Clone)]
pub struct SandboxRequest<'a> {
    pub wasm: &'a [u8],
    pub export: &'a str,
    pub input: &'a str,
    pub capabilities: Vec<Capability>,
    pub workspace_root: Option<PathBuf>,
    pub network_allowlist: Vec<String>,
    pub limits: SandboxLimits,
}

#[derive(Debug)]
struct HostState {
    limits: StoreLimits,
    capabilities: Vec<Capability>,
    workspace_root: Option<PathBuf>,
    network_allowlist: Vec<String>,
    logs: Vec<String>,
    logs_truncated: bool,
    max_output_bytes: usize,
    max_io_bytes: usize,
    max_network_bytes: usize,
    io_used: usize,
}

impl HostState {
    fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    fn log(&mut self, message: String) {
        if self.logs.len() >= MAX_STATUS_BAR_ITEMS * 4 {
            self.logs_truncated = true;
            return;
        }
        self.logs.push(message);
    }
}

const MAX_GUEST_STRING: usize = 4096;
const MAX_LIST_ENTRIES: usize = 256;

const ERR_INVALID: i32 = -1;
const ERR_DENIED: i32 = -2;
const ERR_IO: i32 = -3;
const ERR_LIMIT: i32 = -4;
const ERR_UNSUPPORTED: i32 = -5;

pub fn invoke(request: &SandboxRequest<'_>) -> Result<InvocationResult, SandboxError> {
    let mut config = Config::default();
    config.consume_fuel(true);
    config.allow_start_fn(false);
    config.wasm_multi_memory(false);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, request.wasm).map_err(|e| SandboxError::Compile(e.to_string()))?;

    let limits = StoreLimitsBuilder::new()
        .memory_size(request.limits.memory_bytes)
        .table_elements(request.limits.table_elements)
        .instances(1)
        .memories(1)
        .tables(1)
        .trap_on_grow_failure(true)
        .build();

    let state = HostState {
        limits,
        capabilities: request.capabilities.clone(),
        workspace_root: request.workspace_root.clone(),
        network_allowlist: request.network_allowlist.clone(),
        logs: Vec::new(),
        logs_truncated: false,
        max_output_bytes: request.limits.max_output_bytes,
        max_io_bytes: request.limits.max_io_bytes,
        max_network_bytes: request.limits.max_network_bytes,
        io_used: 0,
    };

    let mut store = Store::new(&engine, state);
    store.limiter(|state| &mut state.limits);
    store
        .set_fuel(request.limits.fuel)
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;

    let mut linker: Linker<HostState> = Linker::new(&engine);
    linker
        .func_wrap(
            "env",
            "nova_log",
            |mut caller: Caller<'_, HostState>, level: i32, ptr: i32, len: i32| {
                if let Ok(bytes) = read_guest(&caller, ptr, len, MAX_GUEST_STRING) {
                    let msg = String::from_utf8_lossy(&bytes).into_owned();
                    let label = match level {
                        0 => "DEBUG",
                        1 => "INFO",
                        2 => "WARN",
                        _ => "ERROR",
                    };
                    caller.data_mut().log(format!("{label} {msg}"));
                }
            },
        )
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;
    linker
        .func_wrap(
            "env",
            "nova_fs_read",
            |mut caller: Caller<'_, HostState>,
             ptr: i32,
             len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                let (caps, root) = {
                    let data = caller.data();
                    (data.capabilities.clone(), data.workspace_root.clone())
                };
                if !caps.contains(&Capability::WorkspaceRead) {
                    deny(&mut caller, "filesystem read", "WorkspaceRead");
                    return ERR_DENIED;
                }
                let Some(root) = root else {
                    deny(&mut caller, "filesystem read", "an open trusted workspace");
                    return ERR_DENIED;
                };
                let rel = match read_guest_string(&caller, ptr, len) {
                    Ok(text) => text,
                    Err(code) => return code,
                };
                let path = match resolve_workspace_path(&root, &rel) {
                    Ok(path) => path,
                    Err(code) => {
                        log_host(&mut caller, "WARN", format!("fs_read rejected path `{rel}`"));
                        return code;
                    }
                };
                let metadata = match std::fs::metadata(&path) {
                    Ok(metadata) if metadata.is_file() => metadata,
                    Ok(_) => {
                        log_host(&mut caller, "WARN", format!("fs_read `{rel}` is not a file"));
                        return ERR_IO;
                    }
                    Err(err) => {
                        log_host(&mut caller, "WARN", format!("fs_read `{rel}` failed: {err}"));
                        return ERR_IO;
                    }
                };
                let max_io = caller.data().max_io_bytes;
                let remaining = max_io.saturating_sub(caller.data().io_used);
                if metadata.len() > remaining as u64 {
                    log_host(
                        &mut caller,
                        "WARN",
                        format!("fs_read `{rel}` exceeded the I/O budget"),
                    );
                    return ERR_LIMIT;
                }
                let data = match std::fs::read(&path) {
                    Ok(data) => data,
                    Err(err) => {
                        log_host(&mut caller, "WARN", format!("fs_read `{rel}` failed: {err}"));
                        return ERR_IO;
                    }
                };
                if data.len() > remaining {
                    log_host(
                        &mut caller,
                        "WARN",
                        format!("fs_read `{rel}` exceeded the I/O budget"),
                    );
                    return ERR_LIMIT;
                }
                let written = match write_guest(&mut caller, out_ptr, out_cap, &data) {
                    Ok(n) => n,
                    Err(code) => return code,
                };
                caller.data_mut().io_used += data.len();
                log_host(
                    &mut caller,
                    "INFO",
                    format!("fs_read `{rel}` ({} bytes)", data.len()),
                );
                written
            },
        )
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;
    linker
        .func_wrap(
            "env",
            "nova_fs_write",
            |mut caller: Caller<'_, HostState>,
             ptr: i32,
             len: i32,
             data_ptr: i32,
             data_len: i32|
             -> i32 {
                let (caps, root) = {
                    let data = caller.data();
                    (data.capabilities.clone(), data.workspace_root.clone())
                };
                if !caps.contains(&Capability::WorkspaceWrite) {
                    deny(&mut caller, "filesystem write", "WorkspaceWrite");
                    return ERR_DENIED;
                }
                let Some(root) = root else {
                    deny(&mut caller, "filesystem write", "an open trusted workspace");
                    return ERR_DENIED;
                };
                let rel = match read_guest_string(&caller, ptr, len) {
                    Ok(text) => text,
                    Err(code) => return code,
                };
                let Some(target) = resolve_workspace_path(&root, &rel).ok() else {
                    log_host(&mut caller, "WARN", format!("fs_write rejected path `{rel}`"));
                    return ERR_INVALID;
                };
                if data_len < 0 {
                    return ERR_INVALID;
                }
                let max_io = caller.data().max_io_bytes;
                let remaining = max_io.saturating_sub(caller.data().io_used);
                if data_len as usize > remaining {
                    log_host(
                        &mut caller,
                        "WARN",
                        format!("fs_write `{rel}` exceeded the I/O budget"),
                    );
                    return ERR_LIMIT;
                }
                let payload = match read_guest(&caller, data_ptr, data_len, data_len as usize) {
                    Ok(bytes) => bytes,
                    Err(code) => return code,
                };
                if let Some(parent) = target.parent() {
                    if let Err(err) = std::fs::create_dir_all(parent) {
                        log_host(&mut caller, "WARN", format!("fs_write `{rel}` failed: {err}"));
                        return ERR_IO;
                    }
                    let root_canonical = match std::fs::canonicalize(&root) {
                        Ok(path) => path,
                        Err(_) => return ERR_IO,
                    };
                    let parent_canonical = match std::fs::canonicalize(parent) {
                        Ok(path) => path,
                        Err(_) => return ERR_IO,
                    };
                    if !parent_canonical.starts_with(&root_canonical) {
                        log_host(
                            &mut caller,
                            "WARN",
                            format!("fs_write rejected escaping parent for `{rel}`"),
                        );
                        return ERR_INVALID;
                    }
                }
                if std::fs::write(&target, &payload).is_err() {
                    log_host(&mut caller, "WARN", format!("fs_write `{rel}` failed"));
                    return ERR_IO;
                }
                caller.data_mut().io_used += payload.len();
                log_host(
                    &mut caller,
                    "INFO",
                    format!("fs_write `{rel}` ({} bytes)", payload.len()),
                );
                0
            },
        )
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;
    linker
        .func_wrap(
            "env",
            "nova_fs_list",
            |mut caller: Caller<'_, HostState>,
             ptr: i32,
             len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                let (caps, root) = {
                    let data = caller.data();
                    (data.capabilities.clone(), data.workspace_root.clone())
                };
                if !caps.contains(&Capability::WorkspaceRead) {
                    deny(&mut caller, "filesystem list", "WorkspaceRead");
                    return ERR_DENIED;
                }
                let Some(root) = root else {
                    deny(&mut caller, "filesystem list", "an open trusted workspace");
                    return ERR_DENIED;
                };
                let rel = match read_guest_string(&caller, ptr, len) {
                    Ok(text) => text,
                    Err(code) => return code,
                };
                let path = if rel.trim().is_empty() {
                    match std::fs::canonicalize(&root) {
                        Ok(path) => path,
                        Err(_) => return ERR_IO,
                    }
                } else {
                    match resolve_workspace_path(&root, &rel) {
                        Ok(path) => path,
                        Err(code) => {
                            log_host(
                                &mut caller,
                                "WARN",
                                format!("fs_list rejected path `{rel}`"),
                            );
                            return code;
                        }
                    }
                };
                let root_canonical = match std::fs::canonicalize(&root) {
                    Ok(path) => path,
                    Err(_) => return ERR_IO,
                };
                let Ok(read_dir) = std::fs::read_dir(&path) else {
                    return ERR_IO;
                };
                let mut entries: Vec<String> = Vec::new();
                for entry in read_dir.flatten().take(MAX_LIST_ENTRIES) {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    if is_dir {
                        if let Ok(canonical) = entry.path().canonicalize() {
                            if !canonical.starts_with(&root_canonical) {
                                continue;
                            }
                        }
                    }
                    entries.push(if is_dir { format!("{name}/") } else { name });
                }
                entries.sort();
                let payload = serde_json::to_vec(&entries).unwrap_or_else(|_| b"[]".to_vec());
                let written = match write_guest(&mut caller, out_ptr, out_cap, &payload) {
                    Ok(n) => n,
                    Err(code) => return code,
                };
                caller.data_mut().io_used += payload.len();
                log_host(&mut caller, "INFO", format!("fs_list `{rel}`"));
                written
            },
        )
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;
    linker
        .func_wrap(
            "env",
            "nova_http_get",
            |mut caller: Caller<'_, HostState>,
             ptr: i32,
             len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                let (caps, allowlist, max_network) = {
                    let data = caller.data();
                    (
                        data.capabilities.clone(),
                        data.network_allowlist.clone(),
                        data.max_network_bytes,
                    )
                };
                if !caps.contains(&Capability::Network) {
                    deny(&mut caller, "http", "Network");
                    return ERR_DENIED;
                }
                let url = match read_guest_string(&caller, ptr, len) {
                    Ok(text) => text,
                    Err(code) => return code,
                };
                let response = match http_get(&url, &allowlist, max_network) {
                    Ok(bytes) => bytes,
                    Err((code, detail)) => {
                        log_host(&mut caller, "WARN", format!("http_get denied: {detail}"));
                        return code;
                    }
                };
                let remaining = caller
                    .data()
                    .max_io_bytes
                    .saturating_sub(caller.data().io_used);
                if response.len() > remaining {
                    log_host(&mut caller, "WARN", "http_get exceeded the I/O budget".to_string());
                    return ERR_LIMIT;
                }
                let written = match write_guest(&mut caller, out_ptr, out_cap, &response) {
                    Ok(n) => n,
                    Err(code) => return code,
                };
                caller.data_mut().io_used += response.len();
                log_host(
                    &mut caller,
                    "INFO",
                    format!("http_get {url} ({} bytes)", response.len()),
                );
                written
            },
        )
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;

    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| SandboxError::Instantiate(e.to_string()))?;
    let output = call_export(&mut store, &instance, request.export, request.input)?;
    let fuel_remaining = store.get_fuel().unwrap_or(0);
    let state = store.into_data();
    Ok(InvocationResult {
        output,
        logs: state.logs,
        fuel_used: request.limits.fuel.saturating_sub(fuel_remaining),
        logs_truncated: state.logs_truncated,
    })
}

fn call_export(
    store: &mut Store<HostState>,
    instance: &wasmi::Instance,
    export: &str,
    input: &str,
) -> Result<String, SandboxError> {
    let memory = instance
        .get_memory(&*store, "memory")
        .ok_or_else(|| SandboxError::MissingExport("memory".to_string()))?;
    let alloc = instance
        .get_typed_func::<i32, i32>(&*store, "nova_alloc")
        .map_err(|_| SandboxError::MissingExport("nova_alloc".to_string()))?;
    let entry = instance
        .get_typed_func::<(i32, i32), i64>(&*store, export)
        .map_err(|_| SandboxError::MissingExport(export.to_string()))?;
    if input.len() > i32::MAX as usize {
        return Err(SandboxError::InvalidOutput("input too large".to_string()));
    }
    let ptr = alloc
        .call(&mut *store, input.len() as i32)
        .map_err(|e| SandboxError::Trap(e.to_string()))?;
    if ptr < 0 {
        return Err(SandboxError::InvalidOutput(
            "nova_alloc returned a negative pointer".to_string(),
        ));
    }
    memory
        .write(&mut *store, ptr as usize, input.as_bytes())
        .map_err(|e| SandboxError::Trap(e.to_string()))?;
    let packed = entry
        .call(&mut *store, (ptr, input.len() as i32))
        .map_err(|e| SandboxError::Trap(e.to_string()))?;
    let bits = packed as u64;
    let out_ptr = (bits >> 32) as usize;
    let out_len = (bits & 0xffff_ffff) as usize;
    if out_len == 0 {
        return Ok(String::new());
    }
    let max_output = store.data().max_output_bytes;
    if out_ptr == 0 || out_len > max_output {
        return Err(SandboxError::InvalidOutput(format!(
            "output of {out_len} bytes exceeds the {} byte limit",
            max_output
        )));
    }
    let mut buffer = vec![0u8; out_len];
    memory
        .read(&*store, out_ptr, &mut buffer)
        .map_err(|e| SandboxError::InvalidOutput(format!("output pointer out of bounds: {e}")))?;
    String::from_utf8(buffer)
        .map_err(|_| SandboxError::InvalidOutput("output was not valid UTF-8".to_string()))
}

fn read_guest(
    caller: &Caller<'_, HostState>,
    ptr: i32,
    len: i32,
    max: usize,
) -> Result<Vec<u8>, i32> {
    if ptr < 0 || len < 0 || (len as usize) > max {
        return Err(ERR_INVALID);
    }
    let memory = guest_memory(caller)?;
    let mut buffer = vec![0u8; len as usize];
    memory
        .read(caller, ptr as usize, &mut buffer)
        .map_err(|_| ERR_INVALID)?;
    Ok(buffer)
}

fn read_guest_string(caller: &Caller<'_, HostState>, ptr: i32, len: i32) -> Result<String, i32> {
    let bytes = read_guest(caller, ptr, len, MAX_GUEST_STRING)?;
    String::from_utf8(bytes).map_err(|_| ERR_INVALID)
}

fn guest_memory(caller: &Caller<'_, HostState>) -> Result<Memory, i32> {
    caller
        .get_export("memory")
        .and_then(Extern::into_memory)
        .ok_or(ERR_IO)
}

fn write_guest(
    caller: &mut Caller<'_, HostState>,
    out_ptr: i32,
    out_cap: i32,
    data: &[u8],
) -> Result<i32, i32> {
    if out_ptr < 0 {
        return Err(ERR_INVALID);
    }
    if out_cap < 0 || data.len() > out_cap as usize {
        return Err(ERR_LIMIT);
    }
    let memory = guest_memory(caller)?;
    memory
        .write(&mut *caller, out_ptr as usize, data)
        .map_err(|_| ERR_INVALID)?;
    Ok(data.len() as i32)
}

fn deny(caller: &mut Caller<'_, HostState>, what: &str, capability: &str) {
    log_host(
        caller,
        "WARN",
        format!("denied {what}: capability `{capability}` is not granted"),
    );
}

fn log_host(caller: &mut Caller<'_, HostState>, level: &str, message: String) {
    caller.data_mut().log(format!("{level} {message}"));
}

pub fn resolve_workspace_path(root: &Path, relative: &str) -> Result<PathBuf, i32> {
    if relative.is_empty()
        || relative.len() > 240
        || relative.contains('\0')
        || relative.starts_with('/')
        || relative.starts_with('\\')
        || relative.contains(':')
    {
        return Err(ERR_INVALID);
    }
    let rel_path = Path::new(relative);
    if rel_path.is_absolute() {
        return Err(ERR_INVALID);
    }
    for component in rel_path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(ERR_INVALID),
        }
    }
    let canonical_root = std::fs::canonicalize(root).map_err(|_| ERR_IO)?;
    let candidate = canonical_root.join(rel_path);
    if let Ok(existing) = std::fs::canonicalize(&candidate) {
        if !existing.starts_with(&canonical_root) {
            return Err(ERR_INVALID);
        }
        return Ok(existing);
    }
    let mut cursor = candidate.clone();
    let mut suffix = Vec::new();
    while !cursor.exists() {
        let Some(name) = cursor.file_name().map(|n| n.to_os_string()) else {
            return Err(ERR_INVALID);
        };
        suffix.push(name);
        let Some(parent) = cursor.parent() else {
            return Err(ERR_INVALID);
        };
        if !parent.starts_with(&canonical_root) {
            return Err(ERR_INVALID);
        }
        cursor = parent.to_path_buf();
    }
    let canonical_existing = std::fs::canonicalize(&cursor).map_err(|_| ERR_IO)?;
    if !canonical_existing.starts_with(&canonical_root) {
        return Err(ERR_INVALID);
    }
    let mut result = canonical_existing;
    for part in suffix.into_iter().rev() {
        result.push(part);
    }
    if !result.starts_with(&canonical_root) {
        return Err(ERR_INVALID);
    }
    Ok(result)
}

pub fn host_allowed(allowed: &[String], host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    allowed.iter().any(|pattern| {
        let pattern = pattern.trim().to_ascii_lowercase();
        if let Some(suffix) = pattern.strip_prefix("*.") {
            host.ends_with(suffix) && host.len() > suffix.len()
        } else if let Some(suffix) = pattern.strip_prefix('.') {
            host == suffix || host.ends_with(&pattern)
        } else {
            host == pattern
        }
    })
}

fn http_get(url: &str, allowlist: &[String], max_bytes: usize) -> Result<Vec<u8>, (i32, String)> {
    let Some(rest) = url.strip_prefix("http://") else {
        return Err((
            ERR_UNSUPPORTED,
            format!("only plain http:// allowlisted endpoints are supported: `{url}`"),
        ));
    };
    if url.contains('@') || url.contains('#') || url.chars().any(char::is_whitespace) {
        return Err((ERR_INVALID, "url contains disallowed characters".to_string()));
    }
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err((ERR_INVALID, "url has no host".to_string()));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => {
            let port: u16 = port
                .parse()
                .map_err(|_| (ERR_INVALID, "invalid port".to_string()))?;
            (host, port)
        }
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err((ERR_INVALID, "url has no host".to_string()));
    }
    if !host_allowed(allowlist, host) {
        return Err((
            ERR_DENIED,
            format!("host `{host}` is not in the network allowlist"),
        ));
    }
    let address = (host, port)
        .to_socket_addrs()
        .map_err(|e| (ERR_IO, format!("resolve `{host}` failed: {e}")))?
        .next()
        .ok_or_else(|| (ERR_IO, format!("resolve `{host}` returned no address")))?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(1500))
        .map_err(|e| (ERR_IO, format!("connect `{host}` failed: {e}")))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(2000)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(2000)));
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: NovaExtensionSandbox\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| (ERR_IO, format!("write failed: {e}")))?;
    let mut raw = Vec::new();
    let limit = max_bytes.saturating_add(64 * 1024);
    let mut chunk = [0u8; 8192];
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if Instant::now() > deadline {
            return Err((ERR_IO, "request timed out".to_string()));
        }
        let read = stream
            .read(&mut chunk)
            .map_err(|e| (ERR_IO, format!("read failed: {e}")))?;
        if read == 0 {
            break;
        }
        raw.extend_from_slice(&chunk[..read]);
        if raw.len() > limit {
            return Err((ERR_LIMIT, "response exceeded the size limit".to_string()));
        }
    }
    let header_end = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| (ERR_IO, "malformed HTTP response".to_string()))?;
    let head = String::from_utf8_lossy(&raw[..header_end]);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| (ERR_IO, "missing HTTP status".to_string()))?;
    if !(200..300).contains(&status) {
        return Err((ERR_IO, format!("HTTP status {status}")));
    }
    let body = raw[header_end + 4..].to_vec();
    if body.len() > max_bytes {
        return Err((ERR_LIMIT, "response exceeded the size limit".to_string()));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    const ECHO_GUEST: &str = r#"
(module
  (import "env" "nova_log" (func $log (param i32 i32 i32)))
  (import "env" "nova_fs_read" (func $fs_read (param i32 i32 i32 i32) (result i32)))
  (import "env" "nova_fs_write" (func $fs_write (param i32 i32 i32 i32) (result i32)))
  (import "env" "nova_fs_list" (func $fs_list (param i32 i32 i32 i32) (result i32)))
  (import "env" "nova_http_get" (func $http_get (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 2)
  (global $bump (mut i32) (i32.const 1024))
  (func $pack (param $p i32) (param $l i32) (result i64)
    (i64.or
      (i64.shl (i64.extend_i32_u (local.get $p)) (i64.const 32))
      (i64.extend_i32_u (local.get $l))))
  (func (export "nova_alloc") (param $len i32) (result i32)
    (local $ptr i32)
    (local.set $ptr (global.get $bump))
    (global.set $bump (i32.add (global.get $bump) (i32.add (local.get $len) (i32.const 8))))
    (local.get $ptr))
  (func (export "nova_run") (param $ptr i32) (param $len i32) (result i64)
    (call $pack (local.get $ptr) (local.get $len)))
  (func $out (param $n i32) (result i64)
    (if (result i64) (i32.gt_s (local.get $n) (i32.const 0))
      (then (call $pack (i32.const 2048) (local.get $n)))
      (else (i64.const 0))))
  (func (export "nova_fs_read_test") (param $ptr i32) (param $len i32) (result i64)
    (call $out (call $fs_read (local.get $ptr) (local.get $len) (i32.const 2048) (i32.const 512))))
  (func (export "nova_fs_list_test") (param $ptr i32) (param $len i32) (result i64)
    (call $out (call $fs_list (local.get $ptr) (local.get $len) (i32.const 2048) (i32.const 512))))
  (func (export "nova_http_test") (param $ptr i32) (param $len i32) (result i64)
    (call $out (call $http_get (local.get $ptr) (local.get $len) (i32.const 2048) (i32.const 512))))
  (func (export "nova_fs_write_test") (param $ptr i32) (param $len i32) (result i64)
    (i32.store8 (i32.const 4096) (i32.const 104))
    (i32.store8 (i32.const 4097) (i32.const 101))
    (i32.store8 (i32.const 4098) (i32.const 108))
    (i32.store8 (i32.const 4099) (i32.const 108))
    (i32.store8 (i32.const 4100) (i32.const 111))
    (drop (call $fs_write (local.get $ptr) (local.get $len) (i32.const 4096) (i32.const 5)))
    (i64.const 0))
  (func (export "nova_log_test") (param $ptr i32) (param $len i32) (result i64)
    (call $log (i32.const 1) (local.get $ptr) (local.get $len))
    (i64.const 0))
)
"#;

    fn run(export: &str, input: &str, caps: Vec<Capability>, root: Option<PathBuf>, allow: Vec<String>) -> InvocationResult {
        invoke(&SandboxRequest {
            wasm: ECHO_GUEST.as_bytes(),
            export,
            input,
            capabilities: caps,
            workspace_root: root,
            network_allowlist: allow,
            limits: SandboxLimits {
                fuel: 5_000_000,
                ..SandboxLimits::default()
            },
        })
        .expect("invocation should not trap")
    }

    fn temp_workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova_sandbox_{}_{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn guest_echo_roundtrips_input_and_logs() {
        let result = run("nova_run", "hello sandbox", vec![], None, vec![]);
        assert_eq!(result.output, "hello sandbox");
        assert!(result.fuel_used > 0);
    }

    #[test]
    fn guest_trap_is_isolated_as_error() {
        let wat = r#"
        (module
          (memory (export "memory") 1)
          (func (export "nova_alloc") (param i32) (result i32) (i32.const 16))
          (func (export "nova_run") (param i32 i32) (result i64) unreachable))
        "#;
        let err = invoke(&SandboxRequest {
            wasm: wat.as_bytes(),
            export: "nova_run",
            input: "x",
            capabilities: vec![],
            workspace_root: None,
            network_allowlist: vec![],
            limits: SandboxLimits::default(),
        })
        .unwrap_err();
        assert!(matches!(err, SandboxError::Trap(_)), "{err}");
    }

    #[test]
    fn infinite_loop_runs_out_of_fuel() {
        let wat = r#"
        (module
          (memory (export "memory") 1)
          (func (export "nova_alloc") (param i32) (result i32) (i32.const 16))
          (func (export "nova_run") (param i32 i32) (result i64)
            (loop $spin (br $spin))
            (i64.const 0)))
        "#;
        let err = invoke(&SandboxRequest {
            wasm: wat.as_bytes(),
            export: "nova_run",
            input: "x",
            capabilities: vec![],
            workspace_root: None,
            network_allowlist: vec![],
            limits: SandboxLimits {
                fuel: 100_000,
                ..SandboxLimits::default()
            },
        })
        .unwrap_err();
        assert!(matches!(err, SandboxError::Trap(_)), "{err}");
    }

    #[test]
    fn memory_growth_past_limit_is_denied() {
        let wat = r#"
        (module
          (memory (export "memory") 1)
          (func (export "nova_alloc") (param i32) (result i32) (i32.const 16))
          (func (export "nova_run") (param i32 i32) (result i64)
            (if (result i64) (i32.eqz (memory.grow (i32.const 4096)))
              (then (i64.const 0))
              (else (i64.const 0)))))
        "#;
        let err = invoke(&SandboxRequest {
            wasm: wat.as_bytes(),
            export: "nova_run",
            input: "x",
            capabilities: vec![],
            workspace_root: None,
            network_allowlist: vec![],
            limits: SandboxLimits {
                memory_bytes: 256 * 1024,
                ..SandboxLimits::default()
            },
        })
        .unwrap_err();
        assert!(matches!(err, SandboxError::Trap(_)), "{err}");
    }

    #[test]
    fn filesystem_requires_capability_and_blocks_traversal() {
        let root = temp_workspace("fs");
        std::fs::write(root.join("allowed.txt"), "safe").unwrap();
        std::fs::write(root.parent().unwrap().join("nova_sandbox_secret.txt"), "secret").unwrap();

        let denied = run("nova_fs_read_test", "allowed.txt", vec![], Some(root.clone()), vec![]);
        assert_eq!(denied.output, "");
        assert!(denied.logs.iter().any(|l| l.contains("denied")), "{:?}", denied.logs);

        let traversal = run(
            "nova_fs_read_test",
            "../nova_sandbox_secret.txt",
            vec![Capability::WorkspaceRead],
            Some(root.clone()),
            vec![],
        );
        assert!(traversal.logs.iter().any(|l| l.contains("rejected")), "{:?}", traversal.logs);

        let absolute = run(
            "nova_fs_read_test",
            "C:/Windows/win.ini",
            vec![Capability::WorkspaceRead],
            Some(root.clone()),
            vec![],
        );
        assert!(absolute.logs.iter().any(|l| l.contains("rejected")), "{:?}", absolute.logs);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filesystem_write_requires_write_and_stays_in_workspace() {
        let root = temp_workspace("write");
        let denied = run(
            "nova_fs_write_test",
            "out.txt",
            vec![Capability::WorkspaceRead],
            Some(root.clone()),
            vec![],
        );
        assert!(!root.join("out.txt").exists());
        assert!(denied.logs.iter().any(|l| l.contains("denied")), "{:?}", denied.logs);

        let allowed = run(
            "nova_fs_write_test",
            "out.txt",
            vec![Capability::WorkspaceRead, Capability::WorkspaceWrite],
            Some(root.clone()),
            vec![],
        );
        assert_eq!(std::fs::read_to_string(root.join("out.txt")).unwrap(), "hello");
        assert!(allowed.logs.iter().any(|l| l.contains("fs_write")), "{:?}", allowed.logs);

        let escaped = run(
            "nova_fs_write_test",
            "../escape.txt",
            vec![Capability::WorkspaceRead, Capability::WorkspaceWrite],
            Some(root.clone()),
            vec![],
        );
        assert!(escaped.logs.iter().any(|l| l.contains("rejected")), "{:?}", escaped.logs);
        assert!(!root.parent().unwrap().join("escape.txt").exists());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn network_is_blocked_without_capability_and_allowlist() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let url = format!("http://127.0.0.1:{port}/hello");
        let denied = run("nova_http_test", &url, vec![], None, vec![]);
        assert!(denied.logs.iter().any(|l| l.contains("denied")), "{:?}", denied.logs);

        let listed = run(
            "nova_http_test",
            &url,
            vec![Capability::Network],
            None,
            vec!["example.com".to_string()],
        );
        assert!(listed.logs.iter().any(|l| l.contains("allowlist")), "{:?}", listed.logs);
    }

    #[test]
    fn network_allowlist_http_get_returns_body() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
            }
        });
        let url = format!("http://127.0.0.1:{port}/hello");
        let result = run(
            "nova_http_test",
            &url,
            vec![Capability::Network],
            None,
            vec!["127.0.0.1".to_string()],
        );
        assert_eq!(result.output, "hello");
        assert!(result.logs.iter().any(|l| l.contains("http_get")), "{:?}", result.logs);
        handle.join().unwrap();
    }

    #[test]
    fn filesystem_list_rejects_escape_and_reports_budget_limits() {
        let root = temp_workspace("list");
        std::fs::write(root.join("allowed.txt"), "safe").unwrap();
        let denied = run(
            "nova_fs_list_test",
            "../",
            vec![Capability::WorkspaceRead],
            Some(root.clone()),
            vec![],
        );
        assert_eq!(denied.output, "");
        assert!(denied.logs.iter().any(|l| l.contains("rejected")), "{:?}", denied.logs);

        let listed = run(
            "nova_fs_list_test",
            "",
            vec![Capability::WorkspaceRead],
            Some(root.clone()),
            vec![],
        );
        assert!(listed.output.contains("allowed.txt"), "{}", listed.output);

        let read_limited = invoke(&SandboxRequest {
            wasm: ECHO_GUEST.as_bytes(),
            export: "nova_fs_read_test",
            input: "allowed.txt",
            capabilities: vec![Capability::WorkspaceRead],
            workspace_root: Some(root.clone()),
            network_allowlist: vec![],
            limits: SandboxLimits {
                max_io_bytes: 2,
                ..SandboxLimits::default()
            },
        })
        .unwrap();
        assert_eq!(read_limited.output, "");
        assert!(
            read_limited.logs.iter().any(|l| l.contains("exceeded the I/O budget")),
            "{:?}",
            read_limited.logs
        );

        let write_limited = invoke(&SandboxRequest {
            wasm: ECHO_GUEST.as_bytes(),
            export: "nova_fs_write_test",
            input: "limited.txt",
            capabilities: vec![Capability::WorkspaceRead, Capability::WorkspaceWrite],
            workspace_root: Some(root.clone()),
            network_allowlist: vec![],
            limits: SandboxLimits {
                max_io_bytes: 2,
                ..SandboxLimits::default()
            },
        })
        .unwrap();
        assert!(!root.join("limited.txt").exists());
        assert!(
            write_limited.logs.iter().any(|l| l.contains("exceeded the I/O budget")),
            "{:?}",
            write_limited.logs
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn host_allowlist_matches_exact_and_wildcard_hosts() {
        let allow = vec!["api.example.com".to_string(), "*.githubusercontent.com".to_string()];
        assert!(host_allowed(&allow, "API.example.com"));
        assert!(host_allowed(&allow, "raw.githubusercontent.com"));
        assert!(!host_allowed(&allow, "githubusercontent.com"));
        assert!(!host_allowed(&allow, "evil.com"));
        assert!(!host_allowed(&allow, "api.example.com.evil.com"));
    }
}
