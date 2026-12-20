use crate::ai::safety::{SecretScan, redact_secrets};
use crate::settings::{AiConfig, AiProvider};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub total_tokens: Option<u64>,
}

impl TokenUsage {
    pub fn merge(&mut self, other: TokenUsage) {
        if other.prompt_tokens.is_some() {
            self.prompt_tokens = other.prompt_tokens;
        }
        if other.completion_tokens.is_some() {
            self.completion_tokens = other.completion_tokens;
        }
        if other.total_tokens.is_some() {
            self.total_tokens = other.total_tokens;
        }
    }

    pub fn total(&self) -> Option<u64> {
        self.total_tokens.or_else(|| {
            match (self.prompt_tokens, self.completion_tokens) {
                (Some(prompt), Some(completion)) => Some(prompt + completion),
                _ => None,
            }
        })
    }

    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(value) = self.prompt_tokens {
            parts.push(format!("prompt {value}"));
        }
        if let Some(value) = self.completion_tokens {
            parts.push(format!("completion {value}"));
        }
        if let Some(value) = self.total() {
            parts.push(format!("total {value}"));
        }
        if parts.is_empty() {
            "usage unavailable".into()
        } else {
            parts.join(" · ")
        }
    }
}

static CURL_HEADER_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderEvent {
    Thinking(String),
    ContentDelta(String),
    AttemptReset,
    Retry {
        attempt: u32,
        max_attempts: u32,
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderErrorKind {
    Cancelled,
    Timeout,
    MalformedOutput,
    Streaming,
    Http,
    Cli,
    Privacy,
    InvalidConfig,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderError {
    pub kind: ProviderErrorKind,
    pub message: String,
    pub retryable: bool,
}

impl ProviderError {
    fn cancelled() -> Self {
        Self {
            kind: ProviderErrorKind::Cancelled,
            message: "AI request was cancelled".into(),
            retryable: false,
        }
    }

    fn timeout(message: impl Into<String>) -> Self {
        Self {
            kind: ProviderErrorKind::Timeout,
            message: message.into(),
            retryable: true,
        }
    }

    fn malformed(message: impl Into<String>) -> Self {
        Self {
            kind: ProviderErrorKind::MalformedOutput,
            message: message.into(),
            retryable: false,
        }
    }

    fn streaming(message: impl Into<String>) -> Self {
        Self::streaming_with(message, false)
    }

    fn streaming_with(message: impl Into<String>, retryable: bool) -> Self {
        Self {
            kind: ProviderErrorKind::Streaming,
            message: message.into(),
            retryable,
        }
    }

    fn http(message: impl Into<String>, retryable: bool) -> Self {
        Self {
            kind: ProviderErrorKind::Http,
            message: message.into(),
            retryable,
        }
    }

    fn cli(message: impl Into<String>, retryable: bool) -> Self {
        Self {
            kind: ProviderErrorKind::Cli,
            message: message.into(),
            retryable,
        }
    }

    fn privacy(message: impl Into<String>) -> Self {
        Self {
            kind: ProviderErrorKind::Privacy,
            message: message.into(),
            retryable: false,
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: ProviderErrorKind::InvalidConfig,
            message: message.into(),
            retryable: false,
        }
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ProviderError {}

pub type CancelFlag = Arc<AtomicBool>;

#[derive(Clone, Debug)]
pub struct ProviderRequest {
    pub provider: AiProvider,
    pub command: String,
    pub arguments: String,
    pub endpoint: String,
    pub model: String,
    pub temperature: f32,
    pub max_tokens: u32,
    pub timeout_secs: u64,
    pub retries: u32,
    pub local_only: bool,
    pub redact_secrets: bool,
    pub system: String,
    pub prompt: String,
}

impl ProviderRequest {
    pub fn from_config(config: &AiConfig, prompt: String, system: String) -> Self {
        Self {
            provider: config.provider,
            command: config.command.clone(),
            arguments: config.arguments.clone(),
            endpoint: config.active_endpoint().to_owned(),
            model: config.active_model().to_owned(),
            temperature: config.temperature,
            max_tokens: config.max_tokens,
            timeout_secs: config.timeout_secs,
            retries: config.retries,
            local_only: config.local_only,
            redact_secrets: config.redact_secrets,
            system,
            prompt,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProviderResponse {
    pub text: String,
    pub usage: Option<TokenUsage>,
    pub provider: AiProvider,
    pub model: String,
    pub attempts: u32,
    pub redaction_summary: Option<String>,
}

pub fn is_local_endpoint(endpoint: &str) -> bool {
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return false;
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        stripped.split(']').next().unwrap_or(stripped)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

pub fn check_privacy(request: &ProviderRequest) -> Result<(), ProviderError> {
    if !request.local_only {
        return Ok(());
    }
    match request.provider {
        AiProvider::OpenAiCompatible | AiProvider::LocalServer => {
            if is_local_endpoint(&request.endpoint) {
                Ok(())
            } else {
                Err(ProviderError::privacy(format!(
                    "Local-only mode blocks remote endpoint '{}'; use a localhost endpoint or turn off local-only mode",
                    request.endpoint
                )))
            }
        }
        AiProvider::GitHubCopilot | AiProvider::Qoder | AiProvider::CustomCommand => {
            Err(ProviderError::privacy(format!(
                "Local-only mode blocks the {} CLI provider because it may contact a remote service; use a local model server instead",
                request.provider.label()
            )))
        }
    }
}

fn cli_command_target(executable: &str) -> (PathBuf, bool) {
    let trimmed = executable.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !trimmed.contains(['/', '\\']) && matches!(lower.as_str(), "qoder" | "qodercli") {
        if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
            let home = PathBuf::from(home);
            let native = home
                .join(".qoder")
                .join("bin")
                .join("qodercli")
                .join("qodercli.exe");
            if native.is_file() {
                return (native, false);
            }
            let dispatcher = home.join(".qoder").join("entry").join("qoder.cmd");
            if dispatcher.is_file() {
                return (dispatcher, true);
            }
        }
    }
    if lower.ends_with(".cmd") || lower.ends_with(".bat") {
        let path = Path::new(trimmed);
        if path.is_file() {
            return (path.to_path_buf(), true);
        }
    }
    (PathBuf::from(trimmed), false)
}

fn batch_safe_prompt(prompt: &str) -> String {
    prompt.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

fn split_cli_arguments(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut quote: Option<char> = None;
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        match quote {
            Some(delimiter) => {
                if ch == delimiter {
                    quote = None;
                } else if ch == '\\' && delimiter == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    has_token = true;
                }
                '\\' => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        has_token = true;
                    }
                }
                ch if ch.is_whitespace() => {
                    if has_token {
                        args.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                }
                _ => {
                    current.push(ch);
                    has_token = true;
                }
            },
        }
    }
    if has_token {
        args.push(current);
    }
    args
}

fn kill_process_tree(child: &mut Child) {
    let pid = child.id().to_string();
    let _ = Command::new("taskkill")
        .args(["/PID", &pid, "/T", "/F"])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
}

pub fn complete(
    request: &ProviderRequest,
    cancel: Option<CancelFlag>,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<ProviderResponse, ProviderError> {
    check_privacy(request)?;
    if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(ProviderError::cancelled());
    }
    let (system, prompt, redaction_summary) = prepare_prompt(request)?;
    let max_attempts = request.retries.saturating_add(1).max(1);
    let timeout = Duration::from_secs(request.timeout_secs.max(1));
    let mut attempt = 0_u32;
    loop {
        attempt += 1;
        if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(ProviderError::cancelled());
        }
        if attempt > 1 {
            progress(ProviderEvent::AttemptReset);
            progress(ProviderEvent::Retry {
                attempt,
                max_attempts,
                reason: "retrying after transient provider error".into(),
            });
        }
        let result = if request.provider.is_http() {
            if request.provider == AiProvider::LocalServer && !is_local_endpoint(&request.endpoint) {
                Err(ProviderError::privacy(format!(
                    "Local model server endpoint '{}' is not a localhost address; configure a local endpoint or switch provider",
                    request.endpoint
                )))
            } else {
                complete_http(
                    request,
                    &system,
                    &prompt,
                    timeout,
                    cancel.clone(),
                    progress,
                )
            }
        } else {
            complete_cli(
                request,
                &system,
                &prompt,
                timeout,
                cancel.clone(),
                progress,
            )
        };
        match result {
            Ok(mut response) => {
                response.attempts = attempt;
                response.redaction_summary = redaction_summary;
                return Ok(response);
            }
            Err(error) => {
                if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return Err(ProviderError::cancelled());
                }
                if !error.retryable || attempt >= max_attempts {
                    return Err(error);
                }
            }
        }
    }
}

fn prepare_prompt(
    request: &ProviderRequest,
) -> Result<(String, String, Option<String>), ProviderError> {
    if request.redact_secrets {
        let system_scan = redact_secrets(&request.system);
        let prompt_scan = redact_secrets(&request.prompt);
        let summary = merge_redaction_summaries(&system_scan, &prompt_scan);
        Ok((system_scan.redacted, prompt_scan.redacted, summary))
    } else {
        Ok((request.system.clone(), request.prompt.clone(), None))
    }
}

fn merge_redaction_summaries(first: &SecretScan, second: &SecretScan) -> Option<String> {
    if !first.has_secrets() && !second.has_secrets() {
        return None;
    }
    let mut combined = first.clone();
    for finding in &second.findings {
        if let Some(existing) = combined
            .findings
            .iter_mut()
            .find(|existing| existing.kind == finding.kind)
        {
            existing.count += finding.count;
        } else {
            combined.findings.push(finding.clone());
        }
    }
    Some(combined.summary())
}

#[derive(Clone)]
struct HttpUrl {
    host: String,
    port: u16,
    host_header: String,
    path: String,
    https: bool,
}

fn parse_url(url: &str) -> Result<HttpUrl, ProviderError> {
    let trimmed = url.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return Err(ProviderError::invalid(format!(
            "Invalid provider endpoint URL: {url}"
        )));
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(ProviderError::invalid(format!(
            "Unsupported provider endpoint scheme '{scheme}'; use http or https"
        )));
    }
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(index) => {
            let path = &rest[index..];
            let path = if path.starts_with('/') {
                path.to_owned()
            } else {
                format!("/{path}")
            };
            (&rest[..index], path)
        }
        None => (rest, "/".to_owned()),
    };
    if authority.is_empty() {
        return Err(ProviderError::invalid(format!(
            "Provider endpoint URL is missing a host: {url}"
        )));
    }
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port, explicit_port) = if let Some(stripped) = authority.strip_prefix('[') {
        let Some((host, remainder)) = stripped.split_once(']') else {
            return Err(ProviderError::invalid(format!("Invalid IPv6 endpoint URL: {url}")));
        };
        let port = remainder
            .strip_prefix(':')
            .and_then(|value| value.parse::<u16>().ok());
        (host.to_owned(), port.unwrap_or(if scheme == "https" { 443 } else { 80 }), port.is_some())
    } else if let Some((host, port_text)) = authority.rsplit_once(':')
        && port_text.chars().all(|ch| ch.is_ascii_digit())
        && !port_text.is_empty()
    {
        let port = port_text
            .parse::<u16>()
            .map_err(|_| ProviderError::invalid(format!("Invalid endpoint port: {url}")))?;
        (host.to_owned(), port, true)
    } else {
        (
            authority.to_owned(),
            if scheme == "https" { 443 } else { 80 },
            false,
        )
    };
    let host_header = if explicit_port {
        format!("{authority}")
    } else {
        authority.to_owned()
    };
    Ok(HttpUrl {
        host,
        port,
        host_header,
        path,
        https: scheme == "https",
    })
}

fn openai_request_body(request: &ProviderRequest, system: &str, prompt: &str) -> String {
    let payload = serde_json::json!({
        "model": request.model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": prompt},
        ],
        "temperature": request.temperature,
        "max_tokens": request.max_tokens,
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    payload.to_string()
}

fn complete_http(
    request: &ProviderRequest,
    system: &str,
    prompt: &str,
    timeout: Duration,
    cancel: Option<CancelFlag>,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<ProviderResponse, ProviderError> {
    let url = parse_url(&request.endpoint)?;
    let body = openai_request_body(request, system, prompt);
    if url.https {
        return complete_https(request, &url, &body, timeout, cancel, progress);
    }
    let deadline = Instant::now() + timeout;
    if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(ProviderError::cancelled());
    }
    let mut tcp = connect_provider(&url, request, deadline, cancel.as_ref())?;
    let request_head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: text/event-stream, application/json\r\nAccept-Encoding: identity\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        url.path,
        url.host_header,
        body.len()
    );
    write_provider_request(&mut tcp, request_head.as_bytes(), body.as_bytes(), deadline, cancel.as_ref())?;
    let _ = tcp.set_read_timeout(Some(Duration::from_millis(100)));
    let mut raw = RawConnection::new(tcp, deadline, cancel);
    let status_line = raw
        .read_line()
        .map_err(map_http_io)?
        .ok_or_else(|| ProviderError::http("Provider closed the connection without a response", true))?;
    let status_line = String::from_utf8_lossy(&status_line);
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| ProviderError::malformed(format!("Malformed HTTP status line: {}", status_line.trim())))?;
    let mut content_type = String::new();
    let mut transfer_chunked = false;
    let mut content_length: Option<usize> = None;
    loop {
        let line = raw
            .read_line()
            .map_err(map_http_io)?
            .ok_or_else(|| ProviderError::http("Provider response headers were truncated", true))?;
        let line = String::from_utf8_lossy(&line);
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            match name.as_str() {
                "content-type" => content_type = value.to_ascii_lowercase(),
                "transfer-encoding" if value.to_ascii_lowercase().contains("chunked") => {
                    transfer_chunked = true;
                }
                "content-length" => content_length = value.parse::<usize>().ok(),
                _ => {}
            }
        }
    }
    let _ = content_type;
    let mode = if transfer_chunked {
        BodyMode::Chunked {
            remaining: 0,
            state: ChunkState::Size,
        }
    } else if let Some(length) = content_length {
        BodyMode::Length(length)
    } else {
        BodyMode::Eof
    };
    let mut body_reader = BufReader::new(HttpBody { raw, mode });
    if !(200..300).contains(&status) {
        let mut snippet = String::new();
        let _ = body_reader
            .by_ref()
            .take(16 * 1024)
            .read_to_string(&mut snippet);
        let retryable = status == 429 || status >= 500;
        let detail = snippet.trim();
        let message = if detail.is_empty() {
            format!("Provider returned HTTP {status}")
        } else {
            format!("Provider returned HTTP {status}: {}", truncate_text(detail, 500))
        };
        return Err(ProviderError::http(message, retryable));
    }
    let (text, usage) = parse_openai_body(&mut body_reader, progress)?;
    Ok(ProviderResponse {
        text,
        usage,
        provider: request.provider,
        model: request.model.clone(),
        attempts: 1,
        redaction_summary: None,
    })
}

fn resolve_host_addresses(
    host: &str,
    port: u16,
    deadline: Instant,
    cancel: Option<&CancelFlag>,
) -> Result<Vec<SocketAddr>, ProviderError> {
    if let Ok(address) = host.parse::<std::net::IpAddr>() {
        return Ok(vec![SocketAddr::new(address, port)]);
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let host_owned = host.to_owned();
    thread::spawn(move || {
        use std::net::ToSocketAddrs;
        let result = (host_owned.as_str(), port)
            .to_socket_addrs()
            .map(|addresses| addresses.collect::<Vec<_>>());
        let _ = sender.send(result);
    });
    loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(ProviderError::cancelled());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(ProviderError::timeout(format!(
                "Timed out resolving provider host '{host}'"
            )));
        }
        match receiver.recv_timeout(remaining.min(Duration::from_millis(100))) {
            Ok(Ok(addresses)) if !addresses.is_empty() => return Ok(addresses),
            Ok(Ok(_)) => {
                return Err(ProviderError::http(
                    format!("Could not resolve provider host '{host}'"),
                    true,
                ));
            }
            Ok(Err(error)) => {
                return Err(ProviderError::http(
                    format!("Could not resolve provider host '{host}': {error}"),
                    true,
                ));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(ProviderError::http(
                    format!("Could not resolve provider host '{host}'"),
                    true,
                ));
            }
        }
    }
}

fn connect_provider(
    url: &HttpUrl,
    request: &ProviderRequest,
    deadline: Instant,
    cancel: Option<&CancelFlag>,
) -> Result<TcpStream, ProviderError> {
    let addresses = resolve_host_addresses(&url.host, url.port, deadline, cancel)?;
    let connect_deadline = deadline.min(Instant::now() + Duration::from_secs(5));
    let mut last_error: Option<std::io::Error> = None;
    loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(ProviderError::cancelled());
        }
        if Instant::now() >= connect_deadline {
            return Err(match last_error {
                Some(error) if error.kind() == std::io::ErrorKind::TimedOut => ProviderError::timeout(
                    format!("Timed out connecting to {}: {error}", request.endpoint),
                ),
                Some(error) => ProviderError::http(
                    format!("Could not connect to {}: {error}", request.endpoint),
                    true,
                ),
                None => ProviderError::timeout(format!(
                    "Timed out connecting to {}",
                    request.endpoint
                )),
            });
        }
        let mut retry_connect = false;
        let mut hard_error = None;
        for address in &addresses {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(ProviderError::cancelled());
            }
            let remaining = connect_deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                retry_connect = true;
                break;
            }
            let slice = remaining.min(Duration::from_millis(250));
            match TcpStream::connect_timeout(address, slice) {
                Ok(stream) => return Ok(stream),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) =>
                {
                    last_error = Some(error);
                    retry_connect = true;
                }
                Err(error) => {
                    last_error = Some(error);
                    hard_error = last_error.take();
                }
            }
        }
        if retry_connect {
            continue;
        }
        if let Some(error) = hard_error.or(last_error.take()) {
            return Err(ProviderError::http(
                format!("Could not connect to {}: {error}", request.endpoint),
                true,
            ));
        }
        return Err(ProviderError::http(
            format!("Could not connect to {}", request.endpoint),
            true,
        ));
    }
}

fn write_provider_request(
    tcp: &mut TcpStream,
    head: &[u8],
    body: &[u8],
    deadline: Instant,
    cancel: Option<&CancelFlag>,
) -> Result<(), ProviderError> {
    let _ = tcp.set_write_timeout(Some(Duration::from_millis(100)));
    let mut payload = Vec::with_capacity(head.len() + body.len());
    payload.extend_from_slice(head);
    payload.extend_from_slice(body);
    let mut sent = 0_usize;
    while sent < payload.len() {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(ProviderError::cancelled());
        }
        if Instant::now() >= deadline {
            return Err(ProviderError::timeout(
                "AI provider timed out while sending the request",
            ));
        }
        match tcp.write(&payload[sent..]) {
            Ok(0) => {
                return Err(ProviderError::http(
                    "Could not send provider request: connection closed",
                    true,
                ));
            }
            Ok(count) => sent += count,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(error) => {
                return Err(ProviderError::http(
                    format!("Could not send provider request: {error}"),
                    true,
                ));
            }
        }
    }
    Ok(())
}

fn truncate_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut cut = max_bytes;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &text[..cut])
}

fn cancelled_io_error() -> std::io::Error {
    std::io::Error::other("nova-ai-cancelled")
}

fn map_http_io(error: std::io::Error) -> ProviderError {
    if error.to_string() == "nova-ai-cancelled" {
        return ProviderError::cancelled();
    }
    match error.kind() {
        std::io::ErrorKind::TimedOut => ProviderError::timeout("AI provider timed out while reading the response"),
        std::io::ErrorKind::Interrupted => ProviderError::cancelled(),
        _ => ProviderError::http(format!("Could not read provider response: {error}"), true),
    }
}

fn parse_curl_status(headers: &str) -> Option<u16> {
    let mut status = None;
    for line in headers.lines() {
        let trimmed = line.trim();
        if trimmed
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http/"))
        {
            status = trimmed
                .split_whitespace()
                .nth(1)
                .and_then(|code| code.parse::<u16>().ok());
        }
    }
    status
}

fn complete_https(
    request: &ProviderRequest,
    url: &HttpUrl,
    body: &str,
    timeout: Duration,
    cancel: Option<CancelFlag>,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<ProviderResponse, ProviderError> {
    let deadline = Instant::now() + timeout;
    let header_path = std::env::temp_dir().join(format!(
        "nova-ai-curl-{}-{}.hdr",
        std::process::id(),
        CURL_HEADER_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let header_guard = TempFileGuard(header_path.clone());
    let mut args: Vec<String> = vec![
        "-sS".into(),
        "-N".into(),
        "-H".into(),
        "Content-Type: application/json".into(),
        "-H".into(),
        "Accept: text/event-stream, application/json".into(),
        "--max-time".into(),
        request.timeout_secs.max(1).to_string(),
        "-X".into(),
        "POST".into(),
        "--data-binary".into(),
        "@-".into(),
        "--dump-header".into(),
        header_path.to_string_lossy().into_owned(),
    ];
    if request.local_only || is_local_endpoint(&request.endpoint) {
        args.push("--noproxy".into());
        args.push("*".into());
    }
    args.push(request.endpoint.clone());
    let mut command = Command::new("curl");
    command
        .args(&args)
        .creation_flags(0x0800_0000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| ProviderError::http(format!("Could not start curl for HTTPS endpoint {}: {error}", request.endpoint), false))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body.as_bytes());
    }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stderr_thread = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_end(&mut bytes);
        }
        bytes
    });
    let child_slot = Arc::new(Mutex::new(Some(child)));
    let done = Arc::new(AtomicBool::new(false));
    let timed_out = Arc::new(AtomicBool::new(false));
    let watcher = spawn_cli_watcher(
        child_slot.clone(),
        cancel.clone(),
        deadline,
        done.clone(),
        timed_out.clone(),
    );
    let parse_result = match stdout {
        Some(stdout) => {
            let mut reader = BufReader::new(stdout);
            parse_openai_body(&mut reader, progress)
        }
        None => Err(ProviderError::http("curl output was unavailable", false)),
    };
    done.store(true, Ordering::Relaxed);
    let _ = watcher.join();
    if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(ProviderError::cancelled());
    }
    if timed_out.load(Ordering::Relaxed) {
        return Err(ProviderError::timeout(format!(
            "AI provider '{}' timed out after {}s",
            request.endpoint, request.timeout_secs
        )));
    }
    let mut child = child_slot
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .ok_or_else(|| ProviderError::cli("curl process handle was lost", false))?;
    if parse_result.is_err() && child.try_wait().ok().flatten().is_none() {
        kill_process_tree(&mut child);
    }
    let status = child
        .wait()
        .map_err(|error| ProviderError::cli(format!("Could not wait for curl: {error}"), false))?;
    let stderr = stderr_thread.join().unwrap_or_default();
    let stderr = String::from_utf8_lossy(&stderr);
    let header_status = std::fs::read_to_string(&header_guard.0)
        .ok()
        .and_then(|headers| parse_curl_status(&headers));
    if let Some(http_status) = header_status
        && !(200..300).contains(&http_status)
    {
        let retryable = http_status == 429 || http_status >= 500;
        let detail = stderr.trim();
        let message = if detail.is_empty() {
            format!("Provider returned HTTP {http_status}")
        } else {
            format!(
                "Provider returned HTTP {http_status}: {}",
                truncate_text(detail, 500)
            )
        };
        return Err(ProviderError::http(message, retryable));
    }
    if !status.success() {
        if parse_result.is_err() && stderr.trim().is_empty() {
            return parse_result.map(|_| unreachable!());
        }
        return Err(ProviderError::http(
            if stderr.trim().is_empty() {
                format!("curl exited with {status}")
            } else {
                format!("curl exited with {status}: {}", truncate_text(stderr.trim(), 500))
            },
            true,
        ));
    }
    let (text, usage) = parse_result?;
    let _ = url;
    Ok(ProviderResponse {
        text,
        usage,
        provider: request.provider,
        model: request.model.clone(),
        attempts: 1,
        redaction_summary: None,
    })
}

struct TempFileGuard(std::path::PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct RawConnection {
    tcp: TcpStream,
    buffer: VecDeque<u8>,
    deadline: Instant,
    cancel: Option<CancelFlag>,
    eof: bool,
}

impl RawConnection {
    fn new(tcp: TcpStream, deadline: Instant, cancel: Option<CancelFlag>) -> Self {
        Self {
            tcp,
            buffer: VecDeque::new(),
            deadline,
            cancel,
            eof: false,
        }
    }

    fn fill(&mut self) -> std::io::Result<bool> {
        if !self.buffer.is_empty() {
            return Ok(true);
        }
        if self.eof {
            return Ok(false);
        }
        loop {
            if self.cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(cancelled_io_error());
            }
            if Instant::now() >= self.deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "AI provider timed out",
                ));
            }
            let mut chunk = [0_u8; 4096];
            match self.tcp.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    return Ok(false);
                }
                Ok(count) => {
                    self.buffer.extend(&chunk[..count]);
                    return Ok(true);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }

    fn read_line(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        let mut line = Vec::new();
        loop {
            if let Some(position) = self.buffer.iter().position(|byte| *byte == b'\n') {
                for _ in 0..=position {
                    if let Some(byte) = self.buffer.pop_front() {
                        line.push(byte);
                    }
                }
                return Ok(Some(line));
            }
            if !self.fill()? {
                if line.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(line));
            }
        }
    }

    fn read_some(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.buffer.is_empty() && !self.fill()? {
            return Ok(0);
        }
        let mut written = 0;
        while written < out.len() {
            let Some(byte) = self.buffer.pop_front() else {
                break;
            };
            out[written] = byte;
            written += 1;
        }
        Ok(written)
    }

    fn read_exact_bytes(&mut self, count: usize) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(count);
        while bytes.len() < count {
            let mut temp = vec![0_u8; count - bytes.len()];
            let read = self.read_some(&mut temp)?;
            if read == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "connection ended before response completed",
                ));
            }
            bytes.extend_from_slice(&temp[..read]);
        }
        Ok(bytes)
    }
}

enum ChunkState {
    Size,
    Data,
    DataCrlf,
    Done,
}

enum BodyMode {
    Eof,
    Length(usize),
    Chunked {
        remaining: usize,
        state: ChunkState,
    },
}

struct HttpBody {
    raw: RawConnection,
    mode: BodyMode,
}

impl Read for HttpBody {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        match &mut self.mode {
            BodyMode::Eof => self.raw.read_some(out),
            BodyMode::Length(remaining) => {
                if *remaining == 0 {
                    return Ok(0);
                }
                let limit = (*remaining).min(out.len());
                let read = self.raw.read_some(&mut out[..limit])?;
                if read == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "provider response body ended early",
                    ));
                }
                *remaining -= read;
                Ok(read)
            }
            BodyMode::Chunked { remaining, state } => loop {
                match state {
                    ChunkState::Done => return Ok(0),
                    ChunkState::Size => {
                        let line = self.raw.read_line()?.ok_or_else(|| {
                            std::io::Error::new(
                                std::io::ErrorKind::UnexpectedEof,
                                "chunked provider response ended",
                            )
                        })?;
                        let line = String::from_utf8_lossy(&line);
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let size_text = trimmed.split(';').next().unwrap_or("").trim();
                        let size = usize::from_str_radix(size_text, 16).map_err(|_| {
                            std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "invalid chunk size in provider response",
                            )
                        })?;
                        if size == 0 {
                            *state = ChunkState::Done;
                            return Ok(0);
                        }
                        *remaining = size;
                        *state = ChunkState::Data;
                    }
                    ChunkState::Data => {
                        let limit = out.len().min(*remaining);
                        let read = self.raw.read_some(&mut out[..limit])?;
                        if read == 0 {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::UnexpectedEof,
                                "chunked provider response ended early",
                            ));
                        }
                        *remaining -= read;
                        if *remaining == 0 {
                            *state = ChunkState::DataCrlf;
                        }
                        return Ok(read);
                    }
                    ChunkState::DataCrlf => {
                        let _ = self.raw.read_exact_bytes(2)?;
                        *state = ChunkState::Size;
                    }
                }
            },
        }
    }
}

fn parse_openai_body<R: BufRead>(
    reader: &mut R,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<(String, Option<TokenUsage>), ProviderError> {
    let mut text = String::new();
    let mut usage: Option<TokenUsage> = None;
    let mut raw_json = String::new();
    let mut saw_sse = false;
    let mut saw_choice = false;
    let mut sse_data: Vec<String> = Vec::new();
    let mut sse_done = false;
    loop {
        let mut line = String::new();
        let count = reader.read_line(&mut line).map_err(map_http_io)?;
        if count == 0 {
            break;
        }
        let raw = line.trim_end_matches(['\r', '\n']);
        if raw.is_empty() {
            if !sse_data.is_empty() {
                let joined = sse_data.join("\n");
                sse_data.clear();
                if dispatch_sse_event(&joined, &mut text, &mut usage, &mut saw_choice, progress)? {
                    sse_done = true;
                    break;
                }
            }
            continue;
        }
        if let Some(data) = raw.strip_prefix("data:") {
            saw_sse = true;
            sse_data.push(data.trim().to_owned());
            continue;
        }
        if raw.starts_with(':')
            || raw.starts_with("event:")
            || raw.starts_with("id:")
            || raw.starts_with("retry:")
        {
            saw_sse = true;
            continue;
        }
        if saw_sse {
            continue;
        }
        raw_json.push_str(raw.trim());
        raw_json.push('\n');
    }
    if !sse_done && !sse_data.is_empty() {
        let joined = sse_data.join("\n");
        let _ = dispatch_sse_event(&joined, &mut text, &mut usage, &mut saw_choice, progress)?;
    }
    if saw_sse {
        if !saw_choice && text.is_empty() && usage.is_none() {
            return Err(ProviderError::malformed(
                "Provider streaming response did not include assistant content",
            ));
        }
        return Ok((text, usage));
    }
    let raw = raw_json.trim();
    if raw.is_empty() {
        return Err(ProviderError::malformed(
            "Provider returned an empty response body",
        ));
    }
    let value: Value = serde_json::from_str(raw)
        .map_err(|error| ProviderError::malformed(format!("Provider returned malformed JSON: {error}")))?;
    let had_choice = apply_openai_event(value, &mut text, &mut usage, progress)?;
    saw_choice |= had_choice;
    if !saw_choice && text.is_empty() && usage.is_none() {
        return Err(ProviderError::malformed(
            "Provider response did not include assistant content",
        ));
    }
    Ok((text, usage))
}

fn dispatch_sse_event(
    data: &str,
    text: &mut String,
    usage: &mut Option<TokenUsage>,
    saw_choice: &mut bool,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<bool, ProviderError> {
    let data = data.trim();
    if data.is_empty() {
        return Ok(false);
    }
    if data == "[DONE]" {
        return Ok(true);
    }
    let value: Value = serde_json::from_str(data).map_err(|error| {
        ProviderError::malformed(format!(
            "Provider returned malformed streaming JSON: {error}"
        ))
    })?;
    let had_choice = apply_openai_event(value, text, usage, progress)?;
    *saw_choice |= had_choice;
    Ok(false)
}

fn transient_error_value(value: &Value) -> bool {
    let status = value
        .get("status")
        .and_then(Value::as_u64)
        .or_else(|| value.get("status_code").and_then(Value::as_u64))
        .or_else(|| value.get("code").and_then(Value::as_u64));
    if status.is_some_and(|status| status == 429 || status >= 500) {
        return true;
    }
    let codes = ["code", "type"]
        .iter()
        .filter_map(|key| value.get(*key))
        .filter_map(|value| {
            value
                .as_str()
                .map(str::to_ascii_lowercase)
                .or_else(|| value.as_u64().map(|number| number.to_string()))
        })
        .collect::<Vec<_>>()
        .join(" ");
    [
        "rate_limit",
        "rate limit",
        "overloaded",
        "server_error",
        "service_unavailable",
        "timeout",
        "temporarily",
        "try again",
    ]
    .iter()
    .any(|needle| codes.contains(needle))
}

fn apply_openai_event(
    value: Value,
    text: &mut String,
    usage: &mut Option<TokenUsage>,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<bool, ProviderError> {
    if let Some(parsed_usage) = parse_usage(&value) {
        match usage {
            Some(existing) => existing.merge(parsed_usage),
            None => *usage = Some(parsed_usage),
        }
    }
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| error.as_str())
            .unwrap_or("provider streaming error");
        let retryable = transient_error_value(error) || transient_error_value(&value);
        return Err(ProviderError::streaming_with(
            format!("Provider streaming error: {message}"),
            retryable,
        ));
    }
    let Some(choices) = value.get("choices").and_then(Value::as_array) else {
        return Ok(false);
    };
    let Some(choice) = choices.first() else {
        return Ok(false);
    };
    if let Some(reasoning) = choice
        .pointer("/delta/reasoning_content")
        .or_else(|| choice.pointer("/delta/reasoning"))
        .and_then(Value::as_str)
        .filter(|reasoning| !reasoning.is_empty())
    {
        progress(ProviderEvent::Thinking(reasoning.to_owned()));
    }
    if let Some(delta) = choice.get("delta") {
        if let Some(content) = content_from_message(delta)
            && !content.is_empty()
        {
            text.push_str(&content);
            progress(ProviderEvent::ContentDelta(content));
        }
    } else if let Some(message) = choice.get("message") {
        if let Some(content) = message.get("content").and_then(Value::as_str)
            && !content.is_empty()
        {
            text.push_str(content);
            progress(ProviderEvent::ContentDelta(content.to_owned()));
        }
    } else if let Some(content) = choice.get("text").and_then(Value::as_str)
        && !content.is_empty()
    {
        text.push_str(content);
        progress(ProviderEvent::ContentDelta(content.to_owned()));
    }
    Ok(true)
}

fn content_from_message(message: &Value) -> Option<String> {
    match message.get("content") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Array(parts)) => {
            let mut text = String::new();
            for part in parts {
                if let Some(piece) = part.get("text").and_then(Value::as_str) {
                    text.push_str(piece);
                }
            }
            if text.is_empty() { None } else { Some(text) }
        }
        _ => None,
    }
}

fn parse_usage(value: &Value) -> Option<TokenUsage> {
    let object = value.get("usage")?.as_object()?;
    let get = |keys: &[&str]| -> Option<u64> {
        keys.iter()
            .find_map(|key| object.get(*key).and_then(Value::as_u64))
    };
    let prompt_tokens = get(&["prompt_tokens", "input_tokens"]);
    let completion_tokens = get(&["completion_tokens", "output_tokens"]);
    let total_tokens = get(&["total_tokens", "total"]);
    if prompt_tokens.is_none() && completion_tokens.is_none() && total_tokens.is_none() {
        return None;
    }
    Some(TokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
    })
}

fn cli_prompt(system: &str, prompt: &str) -> String {
    if system.trim().is_empty() {
        prompt.to_owned()
    } else {
        format!("{system}\n\n{prompt}")
    }
}

fn complete_cli(
    request: &ProviderRequest,
    system: &str,
    prompt: &str,
    timeout: Duration,
    cancel: Option<CancelFlag>,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<ProviderResponse, ProviderError> {
    let executable = request.command.trim();
    if executable.is_empty() {
        return Err(ProviderError::invalid(
            "No AI CLI command is configured for the selected provider",
        ));
    }
    let (executable_path, is_batch) = cli_command_target(executable);
    let qoder_system_flag = request.provider == AiProvider::Qoder && !system.trim().is_empty();
    let mut prompt = if qoder_system_flag {
        prompt.to_owned()
    } else {
        cli_prompt(system, prompt)
    };
    if is_batch {
        prompt = batch_safe_prompt(&prompt);
    }
    let mut command = Command::new(executable_path);
    command.creation_flags(0x0800_0000);
    match request.provider {
        AiProvider::GitHubCopilot => {
            command.args([
                "--no-color",
                "--output-format",
                "json",
                "--deny-tool=read",
                "--deny-tool=write",
                "--deny-tool=shell",
            ]);
        }
        AiProvider::Qoder => {
            command.args([
                "--tools",
                "",
                "--output-format",
                "stream-json",
                "--no-session-persistence",
            ]);
            if qoder_system_flag {
                let system = if is_batch {
                    batch_safe_prompt(system)
                } else {
                    system.to_owned()
                };
                command.arg("--system-prompt").arg(system);
            }
        }
        AiProvider::CustomCommand => {}
        AiProvider::OpenAiCompatible | AiProvider::LocalServer => {
            return Err(ProviderError::invalid(
                "HTTP provider reached the CLI execution path",
            ));
        }
    }
    for argument in split_cli_arguments(&request.arguments) {
        if argument.contains("{prompt}") {
            command.arg(argument.replace("{prompt}", &prompt));
        } else {
            command.arg(argument);
        }
    }
    if !request.arguments.contains("{prompt}") {
        command.arg(&prompt);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| {
        ProviderError::cli(
            format!("Could not start AI command '{executable}': {error}"),
            false,
        )
    })?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stderr_thread = thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_end(&mut bytes);
        }
        bytes
    });
    let child_slot = Arc::new(Mutex::new(Some(child)));
    let done = Arc::new(AtomicBool::new(false));
    let deadline = Instant::now() + timeout;
    let timed_out = Arc::new(AtomicBool::new(false));
    let watcher = spawn_cli_watcher(
        child_slot.clone(),
        cancel.clone(),
        deadline,
        done.clone(),
        timed_out.clone(),
    );
    let output = match stdout {
        Some(stdout) => match request.provider {
            AiProvider::Qoder => stream_qoder(BufReader::new(stdout), progress),
            AiProvider::GitHubCopilot => stream_copilot(BufReader::new(stdout), progress),
            AiProvider::CustomCommand => {
                let mut stdout = stdout;
                let mut bytes = Vec::new();
                match stdout.read_to_end(&mut bytes) {
                    Ok(_) => String::from_utf8(bytes)
                        .map(|text| (text, None))
                        .map_err(|error| {
                            ProviderError::malformed(format!(
                                "AI command returned invalid UTF-8: {error}"
                            ))
                        }),
                    Err(error) => Err(ProviderError::cli(
                        format!("Could not read AI command output: {error}"),
                        true,
                    )),
                }
            }
            AiProvider::OpenAiCompatible | AiProvider::LocalServer => unreachable!(),
        },
        None => Err(ProviderError::cli("AI command output was unavailable", false)),
    };
    done.store(true, Ordering::Relaxed);
    let _ = watcher.join();
    if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(ProviderError::cancelled());
    }
    if timed_out.load(Ordering::Relaxed) {
        return Err(ProviderError::timeout(format!(
            "AI command '{executable}' timed out after {}s",
            request.timeout_secs
        )));
    }
    let mut child = child_slot
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .ok_or_else(|| ProviderError::cli("AI command process handle was lost", false))?;
    if output.is_err() && child.try_wait().ok().flatten().is_none() {
        kill_process_tree(&mut child);
    }
    let status = child.wait().map_err(|error| {
        ProviderError::cli(
            format!("Could not wait for AI command '{executable}': {error}"),
            false,
        )
    })?;
    let stderr = stderr_thread.join().unwrap_or_default();
    let stderr = String::from_utf8_lossy(&stderr);
    if !status.success() {
        if output.is_err() && stderr.trim().is_empty() {
            return output.map(|_| unreachable!());
        }
        let detail = if stderr.trim().is_empty() {
            "no error details".to_owned()
        } else {
            truncate_text(stderr.trim(), 500)
        };
        return Err(ProviderError::cli(
            format!("AI command exited with {status}: {detail}"),
            true,
        ));
    }
    let (text, usage) = output?;
    if text.trim().is_empty() {
        return Err(ProviderError::malformed(format!(
            "AI command '{executable}' returned no output"
        )));
    }
    Ok(ProviderResponse {
        text,
        usage,
        provider: request.provider,
        model: request.model.clone(),
        attempts: 1,
        redaction_summary: None,
    })
}

fn spawn_cli_watcher(
    child_slot: Arc<Mutex<Option<Child>>>,
    cancel: Option<CancelFlag>,
    deadline: Instant,
    done: Arc<AtomicBool>,
    timed_out: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        while !done.load(Ordering::Relaxed) {
            let cancelled = cancel
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Relaxed));
            let expired = Instant::now() >= deadline;
            if cancelled || expired {
                if expired && !cancelled {
                    timed_out.store(true, Ordering::Relaxed);
                }
                if let Ok(mut slot) = child_slot.lock()
                    && let Some(child) = slot.as_mut()
                {
                    kill_process_tree(child);
                }
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    })
}

fn read_cli_line<R: BufRead>(reader: &mut R, line: &mut String) -> Result<bool, ProviderError> {
    line.clear();
    loop {
        match reader.read_line(line) {
            Ok(0) => return Ok(false),
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(ProviderError::cli(
                    format!("Could not read AI command output: {error}"),
                    true,
                ));
            }
        }
    }
}

fn stream_qoder<R: BufRead>(
    mut reader: R,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<(String, Option<TokenUsage>), ProviderError> {
    let mut answer = String::new();
    let mut fallback = String::new();
    let mut result_text = None;
    let mut error = None;
    let mut saw_json = false;
    let mut emitted_thinking = false;
    let mut line = String::new();
    while read_cli_line(&mut reader, &mut line)? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let value = match serde_json::from_str::<Value>(trimmed) {
            Ok(value) => value,
            Err(_) if trimmed.starts_with('{') => {
                return Err(ProviderError::malformed(
                    "Qoder CLI returned malformed JSON output",
                ));
            }
            Err(_) => {
                if !fallback.is_empty() {
                    fallback.push('\n');
                }
                fallback.push_str(trimmed);
                continue;
            }
        };
        saw_json = true;
        match value.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                if let Some(blocks) = value
                    .pointer("/message/content")
                    .and_then(Value::as_array)
                {
                    for block in blocks {
                        match block.get("type").and_then(Value::as_str) {
                            Some("thinking") => {
                                if let Some(text) = block
                                    .get("thinking")
                                    .or_else(|| block.get("text"))
                                    .and_then(Value::as_str)
                                    .filter(|text| !text.is_empty())
                                {
                                    if emitted_thinking && !text.starts_with('\n') {
                                        progress(ProviderEvent::Thinking("\n".into()));
                                    }
                                    emitted_thinking = true;
                                    progress(ProviderEvent::Thinking(text.to_owned()));
                                }
                            }
                            Some("text") => {
                                if let Some(text) = block.get("text").and_then(Value::as_str) {
                                    answer.push_str(text);
                                    if !text.is_empty() {
                                        progress(ProviderEvent::ContentDelta(text.to_owned()));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                } else if let Some(text) = value
                    .pointer("/message/content")
                    .and_then(Value::as_str)
                {
                    answer.push_str(text);
                    if !text.is_empty() {
                        progress(ProviderEvent::ContentDelta(text.to_owned()));
                    }
                }
            }
            Some("result") => {
                if value.get("is_error").and_then(Value::as_bool) == Some(true) {
                    error = Some(qoder_result_error(&value));
                } else if let Some(text) = value
                    .get("result")
                    .and_then(Value::as_str)
                    .filter(|text| !text.trim().is_empty())
                {
                    result_text = Some(text.to_owned());
                }
            }
            Some("error") => {
                error = Some(qoder_result_error(&value));
            }
            _ => {}
        }
    }
    if let Some(error) = error {
        return Err(ProviderError::streaming(error));
    }
    if let Some(text) = result_text {
        return Ok((text, None));
    }
    if saw_json {
        if answer.trim().is_empty() {
            return Err(ProviderError::malformed(
                "Qoder CLI returned no assistant content",
            ));
        }
        Ok((answer, None))
    } else if fallback.trim().is_empty() {
        Err(ProviderError::malformed(
            "Qoder CLI returned an empty response",
        ))
    } else {
        Ok((fallback, None))
    }
}

fn qoder_result_error(value: &Value) -> String {
    let message = value
        .get("error")
        .and_then(|error| {
            error
                .as_str()
                .map(str::to_owned)
                .or_else(|| error.get("message").and_then(Value::as_str).map(str::to_owned))
        })
        .or_else(|| value.get("result").and_then(Value::as_str).map(str::to_owned))
        .or_else(|| value.get("message").and_then(Value::as_str).map(str::to_owned))
        .or_else(|| {
            value
                .get("stop_reason")
                .and_then(Value::as_str)
                .map(|reason| format!("stop reason: {reason}"))
        })
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| "Qoder CLI reported an error".to_owned());
    format!("Qoder CLI error: {message}")
}

fn stream_copilot<R: BufRead>(
    mut reader: R,
    progress: &mut dyn FnMut(ProviderEvent),
) -> Result<(String, Option<TokenUsage>), ProviderError> {
    let mut answer = String::new();
    let mut fallback = String::new();
    let mut result_text = None;
    let mut error = None;
    let mut saw_json = false;
    let mut line = String::new();
    while read_cli_line(&mut reader, &mut line)? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let value = match serde_json::from_str::<Value>(trimmed) {
            Ok(value) => value,
            Err(_) if trimmed.starts_with('{') => {
                return Err(ProviderError::malformed(
                    "Copilot CLI returned malformed JSON output",
                ));
            }
            Err(_) => {
                if !fallback.is_empty() {
                    fallback.push('\n');
                }
                fallback.push_str(trimmed);
                continue;
            }
        };
        saw_json = true;
        let data = value.get("data");
        let delta = |name: &str| {
            data.and_then(|data| data.get(name))
                .and_then(Value::as_str)
        };
        match value.get("type").and_then(Value::as_str) {
            Some("assistant.reasoning_delta") => {
                if let Some(text) = delta("deltaContent").or_else(|| delta("delta"))
                    && !text.is_empty()
                {
                    progress(ProviderEvent::Thinking(text.to_owned()));
                }
            }
            Some("assistant.message_delta") => {
                if let Some(text) = delta("deltaContent").or_else(|| delta("delta")) {
                    answer.push_str(text);
                    if !text.is_empty() {
                        progress(ProviderEvent::ContentDelta(text.to_owned()));
                    }
                }
            }
            Some("assistant.message") if answer.is_empty() => {
                if let Some(text) = data
                    .and_then(|data| data.get("content"))
                    .and_then(Value::as_str)
                {
                    answer.push_str(text);
                    if !text.is_empty() {
                        progress(ProviderEvent::ContentDelta(text.to_owned()));
                    }
                }
            }
            Some("result") => {
                if let Some(text) = value
                    .get("result")
                    .and_then(Value::as_str)
                    .filter(|text| !text.trim().is_empty())
                {
                    result_text = Some(text.to_owned());
                }
            }
            Some("error") | Some("session.error") => {
                let message = value
                    .get("error")
                    .and_then(|error| {
                        error
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| error.get("message").and_then(Value::as_str).map(str::to_owned))
                    })
                    .or_else(|| value.get("message").and_then(Value::as_str).map(str::to_owned))
                    .or_else(|| value.pointer("/data/message").and_then(Value::as_str).map(str::to_owned))
                    .or_else(|| value.pointer("/data/error").and_then(Value::as_str).map(str::to_owned))
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| "Copilot CLI reported an error".to_owned());
                error = Some(format!("Copilot CLI error: {message}"));
            }
            _ => {}
        }
    }
    if let Some(error) = error {
        return Err(ProviderError::streaming(error));
    }
    if answer.trim().is_empty()
        && let Some(text) = result_text
    {
        return Ok((text, None));
    }
    if saw_json {
        if answer.trim().is_empty() {
            return Err(ProviderError::malformed(
                "Copilot CLI returned no assistant content",
            ));
        }
        Ok((answer, None))
    } else if fallback.trim().is_empty() {
        Err(ProviderError::malformed(
            "Copilot CLI returned an empty response",
        ))
    } else {
        Ok((fallback, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicU64;

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-ai-provider-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read_request_body(stream: &mut TcpStream) -> String {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 2048];
        loop {
            let count = match stream.read(&mut chunk) {
                Ok(count) => count,
                Err(_) => return String::new(),
            };
            if count == 0 {
                return String::new();
            }
            buffer.extend_from_slice(&chunk[..count]);
            if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&buffer[..position]).to_ascii_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                let body_start = position + 4;
                while buffer.len() < body_start + length {
                    let count = stream.read(&mut chunk).unwrap_or(0);
                    if count == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..count]);
                }
                let end = (body_start + length).min(buffer.len());
                return String::from_utf8_lossy(&buffer[body_start..end]).to_string();
            }
        }
    }

    fn start_server_once(
        handler: impl FnOnce(&mut TcpStream, String) + Send + 'static,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let body = read_request_body(&mut stream);
                handler(&mut stream, body);
            }
        });
        format!("http://{address}/v1/chat/completions")
    }

    fn write_sse(stream: &mut TcpStream, data: &[&str]) {
        let mut response = String::from(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        );
        for item in data {
            response.push_str("data: ");
            response.push_str(item);
            response.push_str("\n\n");
        }
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    fn http_request(endpoint: &str) -> ProviderRequest {
        ProviderRequest {
            provider: AiProvider::OpenAiCompatible,
            command: String::new(),
            arguments: String::new(),
            endpoint: endpoint.into(),
            model: "fixture-model".into(),
            temperature: 0.1,
            max_tokens: 128,
            timeout_secs: 3,
            retries: 0,
            local_only: false,
            redact_secrets: true,
            system: "system".into(),
            prompt: "hello".into(),
        }
    }

    #[test]
    fn http_provider_streams_sse_usage_and_retries_transient_http_errors() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for attempt in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = read_request_body(&mut stream);
                if attempt == 0 {
                    let _ = stream.write_all(
                        b"HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\nboom",
                    );
                } else {
                    write_sse(
                        &mut stream,
                        &[
                            r#"{"choices":[{"delta":{"reasoning_content":"thinking..."}}]}"#,
                            r#"{"choices":[{"delta":{"content":"Hello "}}]}"#,
                            r#"{"choices":[{"delta":{"content":"world"}}]}"#,
                            r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":2,"total_tokens":12}}"#,
                            "[DONE]",
                        ],
                    );
                }
            }
        });
        let mut request = http_request(&format!("http://{address}/v1/chat/completions"));
        request.retries = 1;
        let mut events = Vec::new();
        let response = complete(&request, None, &mut |event| events.push(event)).unwrap();
        server.join().unwrap();
        assert_eq!(response.text, "Hello world");
        assert_eq!(response.attempts, 2);
        let usage = response.usage.unwrap();
        assert_eq!(usage.prompt_tokens, Some(10));
        assert_eq!(usage.completion_tokens, Some(2));
        assert_eq!(usage.total_tokens, Some(12));
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::Thinking(_))));
        assert!(
            events
                .iter()
                .filter(|event| matches!(event, ProviderEvent::ContentDelta(_)))
                .count()
                >= 2
        );
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::Retry { attempt: 2, .. })));
    }

    #[test]
    fn http_provider_decodes_chunked_sse_and_full_json_responses() {
        let endpoint = start_server_once(|stream, _| {
            let chunks = [
                "data: {\"choices\":[{\"delta\":{\"content\":\"chunked \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"answer\"}}]}\n\n",
                "data: [DONE]\n\n",
            ];
            let mut response = String::from(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            for chunk in chunks {
                response.push_str(&format!("{:x}\r\n{}\r\n", chunk.len(), chunk));
            }
            response.push_str("0\r\n\r\n");
            let _ = stream.write_all(response.as_bytes());
        });
        let request = http_request(&endpoint);
        let response = complete(&request, None, &mut |_| {}).unwrap();
        assert_eq!(response.text, "chunked answer");

        let endpoint = start_server_once(|stream, _| {
            let body = r#"{"choices":[{"message":{"role":"assistant","content":"plain json answer"}}],"usage":{"prompt_tokens":3,"completion_tokens":4}}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let request = http_request(&endpoint);
        let response = complete(&request, None, &mut |_| {}).unwrap();
        assert_eq!(response.text, "plain json answer");
        let usage = response.usage.unwrap();
        assert_eq!(usage.total(), Some(7));
    }

    #[test]
    fn http_provider_surfaces_malformed_streaming_errors_and_malformed_json() {
        let endpoint = start_server_once(|stream, _| {
            write_sse(stream, &["{not valid json"]);
        });
        let error = complete(&http_request(&endpoint), None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);
        assert!(!error.retryable);

        let endpoint = start_server_once(|stream, _| {
            write_sse(stream, &[r#"{"error":{"message":"upstream exploded"}}"#]);
        });
        let error = complete(&http_request(&endpoint), None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Streaming);
        assert!(error.message.contains("upstream exploded"));

        let endpoint = start_server_once(|stream, _| {
            let response =
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 8\r\nConnection: close\r\n\r\n{oops!!!";
            let _ = stream.write_all(response.as_bytes());
        });
        let error = complete(&http_request(&endpoint), None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);
    }

    #[test]
    fn http_provider_enforces_timeout_and_cancellation() {
        let endpoint = start_server_once(|stream, _| {
            thread::sleep(Duration::from_millis(1500));
            write_sse(stream, &["[DONE]"]);
        });
        let mut request = http_request(&endpoint);
        request.timeout_secs = 1;
        let started = Instant::now();
        let error = complete(&request, None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Timeout, "{}", error.message);
        assert!(started.elapsed() < Duration::from_millis(1400));

        let endpoint = start_server_once(|stream, _| {
            let response = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n";
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            thread::sleep(Duration::from_millis(1500));
            let _ = stream.write_all(b"data: [DONE]\n\n");
        });
        let cancel: CancelFlag = Arc::new(AtomicBool::new(false));
        let cancel_thread = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            cancel_thread.store(true, Ordering::Relaxed);
        });
        let mut request = http_request(&endpoint);
        request.timeout_secs = 5;
        let mut events = Vec::new();
        let started = Instant::now();
        let error = complete(&request, Some(cancel), &mut |event| events.push(event)).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Cancelled);
        assert!(started.elapsed() < Duration::from_millis(1200));
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::ContentDelta(text) if text == "partial")));
    }

    #[test]
    fn redacts_secrets_before_http_and_blocks_remote_providers_in_local_only_mode() {
        let (body_sender, body_receiver) = std::sync::mpsc::channel();
        let endpoint = start_server_once(move |stream, body| {
            let _ = body_sender.send(body);
            write_sse(
                stream,
                &[
                    r#"{"choices":[{"delta":{"content":"safe"}}]}"#,
                    "[DONE]",
                ],
            );
        });
        let mut request = http_request(&endpoint);
        request.prompt = "token=sk-proj-abcdefghijklmnop1234 please help".into();
        let response = complete(&request, None, &mut |_| {}).unwrap();
        assert_eq!(response.text, "safe");
        assert!(response.redaction_summary.is_some());
        let captured = body_receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!captured.contains("sk-proj-abcdefghijklmnop1234"));
        assert!(captured.contains("[REDACTED:secret]"));

        let mut remote = http_request("http://example.com/v1/chat/completions");
        remote.local_only = true;
        let error = complete(&remote, None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Privacy);
        assert!(error.message.contains("Local-only"));

        let local_endpoint = start_server_once(|stream, _| {
            write_sse(stream, &[r#"{"choices":[{"delta":{"content":"local ok"}}]}"#, "[DONE]"]);
        });
        let mut local_server = http_request(&local_endpoint);
        local_server.provider = AiProvider::LocalServer;
        local_server.local_only = true;
        let response = complete(&local_server, None, &mut |_| {}).unwrap();
        assert_eq!(response.text, "local ok");
        let mut cli = http_request("http://127.0.0.1:1/v1");
        cli.provider = AiProvider::GitHubCopilot;
        cli.local_only = true;
        let error = complete(&cli, None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Privacy);
    }

    fn write_script(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).unwrap();
        path
    }

    fn cli_request(
        provider: AiProvider,
        command: &std::path::Path,
        arguments: &str,
        timeout_secs: u64,
    ) -> ProviderRequest {
        ProviderRequest {
            provider,
            command: command.to_string_lossy().into_owned(),
            arguments: arguments.into(),
            endpoint: String::new(),
            model: "cli-model".into(),
            temperature: 0.2,
            max_tokens: 128,
            timeout_secs,
            retries: 0,
            local_only: false,
            redact_secrets: true,
            system: "system".into(),
            prompt: "hi".into(),
        }
    }

    #[test]
    fn fixture_cli_providers_cover_streaming_output_errors_and_malformed_json() {
        let dir = temp_dir("cli");
        let qoder_ok = write_script(
            &dir,
            "qoder_ok.cmd",
            "echo {\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"thinking\",\"thinking\":\"plan\"},{\"type\":\"text\",\"text\":\"fixture answer from qoder\"}]}}",
        );
        let mut events = Vec::new();
        let response = complete(
            &cli_request(AiProvider::Qoder, &qoder_ok, "-p", 5),
            None,
            &mut |event| events.push(event),
        )
        .unwrap();
        assert_eq!(response.text, "fixture answer from qoder");
        assert_eq!(response.attempts, 1);
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::Thinking(text) if text == "plan")));

        let malformed = write_script(&dir, "malformed.cmd", "echo {\"type\":");
        let error = complete(
            &cli_request(AiProvider::Qoder, &malformed, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);

        let failing = write_script(
            &dir,
            "failing.cmd",
            "echo {\"type\":\"result\",\"is_error\":true,\"result\":\"fixture failure\"}",
        );
        let error = complete(
            &cli_request(AiProvider::Qoder, &failing, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Streaming);
        assert!(error.message.contains("fixture failure"));

        let copilot_ok = write_script(
            &dir,
            "copilot_ok.cmd",
            "echo {\"type\":\"assistant.reasoning_delta\",\"data\":{\"deltaContent\":\"reason\"}}\r\necho {\"type\":\"assistant.message_delta\",\"data\":{\"deltaContent\":\"hello \"}}\r\necho {\"type\":\"assistant.message_delta\",\"data\":{\"deltaContent\":\"copilot\"}}",
        );
        let mut events = Vec::new();
        let response = complete(
            &cli_request(AiProvider::GitHubCopilot, &copilot_ok, "-p", 5),
            None,
            &mut |event| events.push(event),
        )
        .unwrap();
        assert_eq!(response.text, "hello copilot");
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::Thinking(_))));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ProviderEvent::ContentDelta(_)))
                .count(),
            2
        );

        let custom_ok = write_script(&dir, "custom_ok.cmd", "echo plain custom answer");
        let response = complete(
            &cli_request(AiProvider::CustomCommand, &custom_ok, "", 5),
            None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(response.text.trim(), "plain custom answer");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cli_providers_receive_the_system_prompt_with_the_user_prompt() {
        assert_eq!(cli_prompt("SYS", "USER"), "SYS\n\nUSER");
        assert_eq!(cli_prompt("   ", "USER"), "USER");
        let dir = temp_dir("cli-system");
        let echo_args = write_script(&dir, "echo_args.cmd", "echo %*");
        let mut request = cli_request(AiProvider::CustomCommand, &echo_args, "", 5);
        request.system = "SYS_MARKER".into();
        request.prompt = "USER_MARKER".into();
        let response = complete(&request, None, &mut |_| {}).unwrap();
        assert!(response.text.contains("SYS_MARKER"), "{}", response.text);

        let args_file = dir.join("qoder_args.txt");
        let qoder_args = write_script(
            &dir,
            "qoder_args.cmd",
            &format!(
                "echo %* > \"{}\"\r\necho {{\"type\":\"assistant\",\"message\":{{\"content\":[{{\"type\":\"text\",\"text\":\"ok\"}}]}}}}",
                args_file.display()
            ),
        );
        let mut request = cli_request(AiProvider::Qoder, &qoder_args, "-p", 5);
        request.system = "SYS_MARKER".into();
        request.prompt = "USER_MARKER".into();
        let response = complete(&request, None, &mut |_| {}).unwrap();
        assert_eq!(response.text, "ok");
        let args = std::fs::read_to_string(&args_file).unwrap();
        assert!(args.contains("--system-prompt SYS_MARKER"), "{args}");
        assert!(args.contains("USER_MARKER"), "{args}");
        assert!(!args.contains("SYS_MARKER  USER_MARKER"), "{args}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fixture_cli_provider_times_out_and_cancels_hanging_commands() {
        let dir = temp_dir("cli-hang");
        let hanging = write_script(&dir, "hang.cmd", ":loop\r\ngoto loop");
        let started = Instant::now();
        let error = complete(
            &cli_request(AiProvider::CustomCommand, &hanging, "", 1),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Timeout, "{}", error.message);
        assert!(started.elapsed() < Duration::from_millis(1800));

        let cancel: CancelFlag = Arc::new(AtomicBool::new(false));
        let cancel_thread = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            cancel_thread.store(true, Ordering::Relaxed);
        });
        let started = Instant::now();
        let error = complete(
            &cli_request(AiProvider::CustomCommand, &hanging, "", 5),
            Some(cancel),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Cancelled, "{}", error.message);
        assert!(started.elapsed() < Duration::from_millis(1200));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn http_provider_handles_multiline_sse_events_empty_streams_and_in_band_retries() {
        let endpoint = start_server_once(|stream, _| {
            let response = concat!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                "event: message\n",
                "id: 1\n",
                ": keepalive\n",
                "data: {\"choices\":[{\"delta\":\n",
                "data: {\"content\":\"multi\"}}]}\n",
                "\n",
                "data: [DONE]\n",
                "\n",
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        });
        let response = complete(&http_request(&endpoint), None, &mut |_| {}).unwrap();
        assert_eq!(response.text, "multi");

        let endpoint = start_server_once(|stream, _| {
            write_sse(stream, &["[DONE]"]);
        });
        let error = complete(&http_request(&endpoint), None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);

        let endpoint = start_server_once(|stream, _| {
            let response =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata:\n\ndata: [DONE]\n\n";
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        });
        let error = complete(&http_request(&endpoint), None, &mut |_| {}).unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for attempt in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = read_request_body(&mut stream);
                if attempt == 0 {
                    write_sse(
                        &mut stream,
                        &[
                            r#"{"error":{"message":"overloaded","type":"server_error"}}"#,
                            "[DONE]",
                        ],
                    );
                } else {
                    write_sse(
                        &mut stream,
                        &[r#"{"choices":[{"delta":{"content":"recovered"}}]}"#, "[DONE]"],
                    );
                }
            }
        });
        let mut request = http_request(&format!("http://{address}/v1/chat/completions"));
        request.retries = 1;
        let mut events = Vec::new();
        let response = complete(&request, None, &mut |event| events.push(event)).unwrap();
        server.join().unwrap();
        assert_eq!(response.text, "recovered");
        assert_eq!(response.attempts, 2);
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::AttemptReset)));
        assert!(events.iter().any(|event| matches!(event, ProviderEvent::Retry { attempt: 2, .. })));
    }

    #[test]
    fn cli_argument_tokenizer_and_curl_status_parser_handle_edges() {
        assert_eq!(
            split_cli_arguments(r#"-p "hello world" --flag 'x y' plain"#),
            vec!["-p", "hello world", "--flag", "x y", "plain"]
        );
        assert_eq!(
            split_cli_arguments(r#"a\ b "escaped \"quote\"""#),
            vec!["a b", "escaped \"quote\""]
        );
        assert!(split_cli_arguments("   ").is_empty());
        assert_eq!(
            parse_curl_status("HTTP/1.1 100 Continue\r\nX: y\r\n\r\nHTTP/2 503 Service Unavailable\r\n\r\n"),
            Some(503)
        );
        assert_eq!(parse_curl_status("HTTP/1.1 200 OK\r\n"), Some(200));
        assert_eq!(parse_curl_status(""), None);
        assert_eq!(parse_curl_status("garbage"), None);
    }

    #[test]
    fn fixture_cli_providers_reject_error_events_empty_output_and_surface_stderr() {
        let dir = temp_dir("cli-errors");
        let qoder_error = write_script(
            &dir,
            "qoder_error.cmd",
            "echo {\"type\":\"error\",\"message\":\"quota exhausted\"}",
        );
        let error = complete(
            &cli_request(AiProvider::Qoder, &qoder_error, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Streaming);
        assert!(error.message.contains("quota exhausted"), "{}", error.message);

        let qoder_empty = write_script(
            &dir,
            "qoder_empty.cmd",
            "echo {\"type\":\"assistant\",\"message\":{\"content\":[]}}",
        );
        let error = complete(
            &cli_request(AiProvider::Qoder, &qoder_empty, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);

        let qoder_silent = write_script(&dir, "qoder_silent.cmd", "rem no output");
        let error = complete(
            &cli_request(AiProvider::Qoder, &qoder_silent, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);

        let qoder_stderr = write_script(&dir, "qoder_stderr.cmd", "echo boom 1>&2\r\nexit /b 3");
        let error = complete(
            &cli_request(AiProvider::Qoder, &qoder_stderr, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Cli, "{}", error.message);
        assert!(error.message.contains("boom"), "{}", error.message);

        let copilot_error = write_script(
            &dir,
            "copilot_error.cmd",
            "echo {\"type\":\"session.error\",\"data\":{\"message\":\"auth failed\"}}",
        );
        let error = complete(
            &cli_request(AiProvider::GitHubCopilot, &copilot_error, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::Streaming);
        assert!(error.message.contains("auth failed"), "{}", error.message);

        let copilot_empty = write_script(
            &dir,
            "copilot_empty.cmd",
            "echo {\"type\":\"assistant.message\",\"data\":{}}",
        );
        let error = complete(
            &cli_request(AiProvider::GitHubCopilot, &copilot_empty, "-p", 5),
            None,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::MalformedOutput);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parses_local_endpoints_and_usage_summary() {
        assert!(is_local_endpoint("http://127.0.0.1:11434/v1/chat/completions"));
        assert!(is_local_endpoint("http://localhost:8080/v1"));
        assert!(is_local_endpoint("https://[::1]:8443/v1"));
        assert!(!is_local_endpoint("https://api.openai.com/v1/chat/completions"));
        assert!(!is_local_endpoint("ftp://127.0.0.1/v1"));
        let usage = TokenUsage {
            prompt_tokens: Some(10),
            completion_tokens: Some(5),
            total_tokens: None,
        };
        assert_eq!(usage.total(), Some(15));
        assert!(usage.summary().contains("total 15"));
    }
}
