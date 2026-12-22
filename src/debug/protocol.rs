use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq)]
pub enum DapIncoming {
    Response {
        request_seq: i64,
        command: String,
        success: bool,
        message: Option<String>,
        body: Value,
    },
    Event {
        event: String,
        body: Value,
    },
    ReverseRequest {
        seq: i64,
        command: String,
        arguments: Value,
    },
    Timeout {
        request_seq: i64,
        command: String,
    },
    Error(String),
}

#[derive(Clone, Debug)]
struct PendingRequest {
    command: String,
    sent: Instant,
    timeout: Duration,
}

pub struct DapClient {
    outbound: Option<Sender<Value>>,
    incoming: Receiver<Result<Value, String>>,
    pub logs: Receiver<String>,
    child: Option<Child>,
    pending: HashMap<i64, PendingRequest>,
    next_seq: i64,
    closed: bool,
}

impl DapClient {
    fn new(
        outbound: Sender<Value>,
        incoming: Receiver<Result<Value, String>>,
        logs: Receiver<String>,
        child: Option<Child>,
    ) -> Self {
        Self {
            outbound: Some(outbound),
            incoming,
            logs,
            child,
            pending: HashMap::new(),
            next_seq: 1,
            closed: false,
        }
    }

    pub(crate) fn inline_pair() -> (Self, Receiver<Value>, Sender<Result<Value, String>>) {
        let (out_tx, out_rx) = mpsc::channel();
        let (in_tx, in_rx) = mpsc::channel();
        let (_log_tx, log_rx) = mpsc::channel();
        (
            Self::new(out_tx, in_rx, log_rx, None),
            out_rx,
            in_tx,
        )
    }

    #[cfg(test)]
    pub fn in_memory() -> (Self, Receiver<Value>, Sender<Result<Value, String>>) {
        Self::inline_pair()
    }

    pub(crate) fn connect(host: &str, port: u16) -> Result<Self, String> {
        let stream = TcpStream::connect((host, port))
            .map_err(|error| format!("Failed to connect to debug adapter at {host}:{port}: {error}"))?;
        let _ = stream.set_nodelay(true);
        let mut writer = stream
            .try_clone()
            .map_err(|error| format!("Failed to clone debug adapter socket: {error}"))?;
        let mut reader = BufReader::new(stream);
        let (out_tx, out_rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            while let Ok(message) = out_rx.recv() {
                if write_message(&mut writer, &message).is_err() {
                    break;
                }
            }
        });
        let (in_tx, in_rx) = mpsc::channel::<Result<Value, String>>();
        std::thread::spawn(move || loop {
            match read_message(&mut reader) {
                Ok(Some(message)) => {
                    if in_tx.send(Ok(message)).is_err() {
                        break;
                    }
                }
                Ok(None) => {
                    let _ = in_tx.send(Err("Debug adapter closed the connection".into()));
                    break;
                }
                Err(error) => {
                    let _ = in_tx.send(Err(format!("Debug adapter protocol error: {error}")));
                    break;
                }
            }
        });
        let (_log_tx, log_rx) = mpsc::channel::<String>();
        Ok(Self::new(out_tx, in_rx, log_rx, None))
    }

    #[cfg(windows)]
    pub(crate) fn connect_named_pipe(path: &str) -> Result<Self, String> {
        let stream = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|error| format!("Failed to connect to debug adapter named pipe {path}: {error}"))?;
        let mut writer = stream
            .try_clone()
            .map_err(|error| format!("Failed to clone debug adapter named pipe {path}: {error}"))?;
        let mut reader = BufReader::new(stream);
        let (out_tx, out_rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            while let Ok(message) = out_rx.recv() {
                if write_message(&mut writer, &message).is_err() {
                    break;
                }
            }
        });
        let (in_tx, in_rx) = mpsc::channel::<Result<Value, String>>();
        std::thread::spawn(move || loop {
            match read_message(&mut reader) {
                Ok(Some(message)) => {
                    if in_tx.send(Ok(message)).is_err() {
                        break;
                    }
                }
                Ok(None) => {
                    let _ = in_tx.send(Err("Debug adapter closed the connection".into()));
                    break;
                }
                Err(error) => {
                    let _ = in_tx.send(Err(format!("Debug adapter protocol error: {error}")));
                    break;
                }
            }
        });
        let (_log_tx, log_rx) = mpsc::channel::<String>();
        Ok(Self::new(out_tx, in_rx, log_rx, None))
    }

    #[cfg(not(windows))]
    pub(crate) fn connect_named_pipe(_path: &str) -> Result<Self, String> {
        Err("Debug adapter named pipes are only supported on Windows".into())
    }

    pub fn spawn(
        program: &std::path::Path,
        args: &[String],
        cwd: Option<&std::path::Path>,
        env: &HashMap<String, String>,
    ) -> Result<Self, String> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        for (key, value) in env {
            command.env(key, value);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("Failed to start debug adapter {}: {error}", program.display()))?;
        let stdin = child.stdin.take().ok_or_else(|| "Adapter stdin unavailable".to_string())?;
        let stdout = child.stdout.take().ok_or_else(|| "Adapter stdout unavailable".to_string())?;
        let stderr = child.stderr.take();

        let (out_tx, out_rx) = mpsc::channel::<Value>();
        std::thread::spawn(move || {
            let mut writer = stdin;
            while let Ok(message) = out_rx.recv() {
                if write_message(&mut writer, &message).is_err() {
                    break;
                }
            }
        });

        let (in_tx, in_rx) = mpsc::channel::<Result<Value, String>>();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                match read_message(&mut reader) {
                    Ok(Some(message)) => {
                        if in_tx.send(Ok(message)).is_err() {
                            break;
                        }
                    }
                    Ok(None) => {
                        let _ = in_tx.send(Err("Debug adapter closed the connection".into()));
                        break;
                    }
                    Err(error) => {
                        let _ = in_tx.send(Err(format!("Debug adapter protocol error: {error}")));
                        break;
                    }
                }
            }
        });

        let (log_tx, log_rx) = mpsc::channel::<String>();
        if let Some(stderr) = stderr {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                while reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
                    let _ = log_tx.send(line.trim_end().to_string());
                    line.clear();
                }
            });
        }

        Ok(Self::new(out_tx, in_rx, log_rx, Some(child)))
    }

    pub fn clear_pending(&mut self) {
        self.pending.clear();
    }

    pub fn request(&mut self, command: &str, arguments: Option<Value>) -> Option<i64> {
        self.request_with_timeout(command, arguments, DEFAULT_REQUEST_TIMEOUT)
    }

    pub fn request_with_timeout(
        &mut self,
        command: &str,
        arguments: Option<Value>,
        timeout: Duration,
    ) -> Option<i64> {
        let Some(outbound) = self.outbound.as_ref() else {
            return None;
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        let mut message = json!({
            "seq": seq,
            "type": "request",
            "command": command,
        });
        if let Some(arguments) = arguments {
            message["arguments"] = arguments;
        }
        if outbound.send(message).is_err() {
            self.closed = true;
            return None;
        }
        self.pending.insert(
            seq,
            PendingRequest {
                command: command.to_string(),
                sent: Instant::now(),
                timeout,
            },
        );
        Some(seq)
    }

    pub fn respond(&mut self, request_seq: i64, command: &str, success: bool, message: Option<&str>, body: Option<Value>) {
        let Some(outbound) = self.outbound.as_ref() else {
            return;
        };
        let seq = self.next_seq;
        self.next_seq += 1;
        let mut response = json!({
            "seq": seq,
            "type": "response",
            "request_seq": request_seq,
            "success": success,
            "command": command,
        });
        if let Some(message) = message {
            response["message"] = json!(message);
        }
        if let Some(body) = body {
            response["body"] = body;
        }
        let _ = outbound.send(response);
    }

    pub fn cancel_request(&mut self, request_seq: i64) {
        let _ = self.request(
            "cancel",
            Some(json!({ "requestId": request_seq })),
        );
    }

    pub fn poll(&mut self, now: Instant) -> Vec<DapIncoming> {
        let mut events = Vec::new();
        loop {
            match self.incoming.try_recv() {
                Ok(Ok(message)) => self.decode_message(message, &mut events),
                Ok(Err(error)) => {
                    if !self.closed {
                        self.closed = true;
                        events.push(DapIncoming::Error(error));
                    }
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.closed {
                        self.closed = true;
                        events.push(DapIncoming::Error("Debug adapter channel closed".into()));
                    }
                    break;
                }
            }
        }
        let expired: Vec<i64> = self
            .pending
            .iter()
            .filter(|(_, pending)| now.saturating_duration_since(pending.sent) >= pending.timeout)
            .map(|(seq, _)| *seq)
            .collect();
        for seq in expired {
            if let Some(pending) = self.pending.remove(&seq) {
                self.cancel_request(seq);
                events.push(DapIncoming::Timeout {
                    request_seq: seq,
                    command: pending.command,
                });
            }
        }
        events
    }

    fn decode_message(&mut self, message: Value, events: &mut Vec<DapIncoming>) {
        match message.get("type").and_then(Value::as_str) {
            Some("response") => {
                let request_seq = message.get("request_seq").and_then(Value::as_i64).unwrap_or(0);
                let success = message.get("success").and_then(Value::as_bool).unwrap_or(false);
                let message_text = message.get("message").and_then(Value::as_str).map(str::to_string);
                let body = message.get("body").cloned().unwrap_or(Value::Null);
                let command = self
                    .pending
                    .remove(&request_seq)
                    .map(|pending| pending.command)
                    .or_else(|| message.get("command").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_default();
                events.push(DapIncoming::Response {
                    request_seq,
                    command,
                    success,
                    message: message_text,
                    body,
                });
            }
            Some("event") => {
                let event = message.get("event").and_then(Value::as_str).unwrap_or_default().to_string();
                let body = message.get("body").cloned().unwrap_or(Value::Null);
                events.push(DapIncoming::Event { event, body });
            }
            Some("request") => {
                let seq = message.get("seq").and_then(Value::as_i64).unwrap_or(0);
                let command = message.get("command").and_then(Value::as_str).unwrap_or_default().to_string();
                let arguments = message.get("arguments").cloned().unwrap_or(Value::Null);
                events.push(DapIncoming::ReverseRequest {
                    seq,
                    command,
                    arguments,
                });
            }
            _ => {}
        }
    }

    pub fn shutdown(&mut self) {
        self.outbound = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for DapClient {
    fn drop(&mut self) {
        self.outbound = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn encode_message(message: &Value) -> Vec<u8> {
    let body = serde_json::to_vec(message).unwrap_or_else(|_| b"{}".to_vec());
    let mut encoded = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    encoded.extend_from_slice(&body);
    encoded
}

pub fn write_message(writer: &mut impl Write, message: &Value) -> std::io::Result<()> {
    writer.write_all(&encode_message(message))?;
    writer.flush()
}

pub fn read_message(reader: &mut impl BufRead) -> std::io::Result<Option<Value>> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let Some(length) = content_length else {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "missing Content-Length"));
    };
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framing_roundtrips_bodies_with_unicode_and_newlines() {
        let message = json!({"seq": 1, "type": "event", "event": "output", "body": {"output": "héllo\r\n世界"}});
        let encoded = encode_message(&message);
        let header = format!("Content-Length: {}\r\n\r\n", message.to_string().len());
        assert!(String::from_utf8_lossy(&encoded).starts_with(&header));
        let mut cursor = Cursor::new(encoded);
        let decoded = read_message(&mut cursor).unwrap().unwrap();
        assert_eq!(decoded, message);
        assert!(read_message(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn request_response_and_timeout_flow() {
        let (mut client, outbound, inbound) = DapClient::in_memory();
        let seq = client.request("initialize", Some(json!({"adapterID": "test"}))).unwrap();
        let sent = outbound.recv().unwrap();
        assert_eq!(sent["command"], "initialize");
        let now = Instant::now();
        inbound
            .send(Ok(json!({
                "seq": 1,
                "type": "response",
                "request_seq": seq,
                "success": true,
                "command": "initialize",
                "body": {"supportsConfigurationDoneRequest": true}
            })))
            .unwrap();
        let events = client.poll(now);
        assert!(matches!(
            &events[0],
            DapIncoming::Response { command, success, .. } if command == "initialize" && *success
        ));

        let timed_out = client
            .request_with_timeout("threads", None, Duration::from_millis(5))
            .unwrap();
        let _ = outbound.recv().unwrap();
        std::thread::sleep(Duration::from_millis(12));
        let events = client.poll(Instant::now());
        assert!(events.iter().any(|event| matches!(
            event,
            DapIncoming::Timeout { request_seq, command } if *request_seq == timed_out && command == "threads"
        )));
        let cancel = outbound.try_recv().unwrap();
        assert_eq!(cancel["command"], "cancel");
        assert_eq!(cancel["arguments"]["requestId"], timed_out);
    }
}
