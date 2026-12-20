use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use sha2::{Digest, Sha256};

use crate::platform::cli::LaunchRequest;

const MAX_MESSAGE_BYTES: usize = 64 * 1024;

static INBOX: OnceLock<Mutex<VecDeque<LaunchRequest>>> = OnceLock::new();

fn inbox() -> &'static Mutex<VecDeque<LaunchRequest>> {
    INBOX.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub(crate) fn take_pending() -> Vec<LaunchRequest> {
    let mut queue = inbox().lock().unwrap_or_else(|poison| poison.into_inner());
    queue.drain(..).collect()
}

pub(crate) fn pipe_name_for(data_dir: &Path) -> String {
    let normalized = data_dir
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    format!(
        "\\\\.\\pipe\\nova-editor-{}",
        crate::extensions::signature::encode_hex(&digest[..8])
    )
}

pub(crate) enum InstanceRole {
    Primary(PrimaryGuard),
    Forwarded,
}

pub(crate) struct PrimaryGuard {
    stop: Arc<AtomicBool>,
    pipe_name: String,
}

impl Drop for PrimaryGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the listener blocked in ConnectNamedPipe so it observes `stop`.
        let _ = send_to_pipe(&self.pipe_name, b"");
    }
}

pub(crate) fn claim_or_forward(pipe_name: &str, request: &LaunchRequest) -> Result<InstanceRole, String> {
    let payload = serde_json::to_vec(&request.forwarded_without_location())
        .map_err(|error| error.to_string())?;
    if payload.len() + 1 > MAX_MESSAGE_BYTES {
        return Err("launch request is too large to forward".to_owned());
    }
    // If an instance already owns the pipe, hand the request to it.
    if send_to_pipe(pipe_name, &payload).is_ok() {
        return Ok(InstanceRole::Forwarded);
    }
    // Try to become the primary instance.
    match start_listener(pipe_name) {
        Ok(guard) => Ok(InstanceRole::Primary(guard)),
        Err(create_error) => {
            // Another instance may have won the race (or is busy). Retry forwarding briefly.
            for _ in 0..20 {
                if send_to_pipe(pipe_name, &payload).is_ok() {
                    return Ok(InstanceRole::Forwarded);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(format!("could not contact or host the single-instance pipe: {create_error}"))
        }
    }
}

#[cfg(windows)]
fn send_to_pipe(pipe_name: &str, payload: &[u8]) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_PIPE_BUSY, GENERIC_WRITE, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING, WriteFile};
    use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

    let wide_name = crate::platform::windows::wide(pipe_name);
    let mut message = payload.to_vec();
    if !message.is_empty() {
        message.push(b'\n');
    }
    for _ in 0..8 {
        unsafe {
            let handle = CreateFileW(
                wide_name.as_ptr(),
                GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                let error = GetLastError();
                if error == ERROR_PIPE_BUSY {
                    WaitNamedPipeW(wide_name.as_ptr(), 250);
                    continue;
                }
                return Err(format!("pipe connect failed (error {error})"));
            }
            if message.is_empty() {
                CloseHandle(handle);
                return Ok(());
            }
            let mut written = 0u32;
            let ok = WriteFile(
                handle,
                message.as_ptr(),
                message.len() as u32,
                &mut written,
                null_mut(),
            );
            let write_error = GetLastError();
            CloseHandle(handle);
            if ok != 0 && written as usize == message.len() {
                return Ok(());
            }
            return Err(format!("pipe write failed (error {write_error})"));
        }
    }
    Err("pipe remained busy".to_owned())
}

#[cfg(not(windows))]
fn send_to_pipe(_pipe_name: &str, _payload: &[u8]) -> Result<(), String> {
    Err("single-instance forwarding is only supported on Windows".to_owned())
}

#[cfg(windows)]
fn start_listener(pipe_name: &str) -> Result<PrimaryGuard, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, GetLastError, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, ReadFile,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
        PIPE_WAIT,
    };

    let wide_name = crate::platform::windows::wide(pipe_name);
    unsafe {
        let handle = CreateNamedPipeW(
            wide_name.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            MAX_MESSAGE_BYTES as u32 * 2,
            MAX_MESSAGE_BYTES as u32 * 2,
            0,
            null(),
        );
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            let error = GetLastError();
            return Err(format!("named pipe creation failed (error {error})"));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle_value = handle as usize;
        let _thread = std::thread::Builder::new()
            .name("nova-single-instance".to_owned())
            .spawn(move || {
                let handle = handle_value as windows_sys::Win32::Foundation::HANDLE;
                loop {
                    if thread_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let connected = ConnectNamedPipe(handle, null_mut());
                    let connect_error = GetLastError();
                    if connected == 0 {
                        if connect_error != ERROR_PIPE_CONNECTED && connect_error != ERROR_NO_DATA {
                            break;
                        }
                    }
                    let mut bytes = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        let mut read = 0u32;
                        let ok = ReadFile(
                            handle,
                            chunk.as_mut_ptr(),
                            chunk.len() as u32,
                            &mut read,
                            null_mut(),
                        );
                        if ok == 0 || read == 0 {
                            break;
                        }
                        let take = (read as usize).min(MAX_MESSAGE_BYTES.saturating_sub(bytes.len()));
                        bytes.extend_from_slice(&chunk[..take]);
                        if bytes.contains(&b'\n') || bytes.len() >= MAX_MESSAGE_BYTES {
                            break;
                        }
                    }
                    DisconnectNamedPipe(handle);
                    if let Some(newline) = bytes.iter().position(|byte| *byte == b'\n') {
                        bytes.truncate(newline);
                    }
                    if bytes.is_empty() {
                        continue;
                    }
                    match serde_json::from_slice::<LaunchRequest>(&bytes) {
                        Ok(request) => {
                            inbox()
                                .lock()
                                .unwrap_or_else(|poison| poison.into_inner())
                                .push_back(request.forwarded_without_location());
                        }
                        Err(error) => {
                            crate::platform::logging::warn(
                                "instance",
                                &format!("ignored malformed forwarded launch request: {error}"),
                            );
                        }
                    }
                }
                CloseHandle(handle);
            })
            .map_err(|error| format!("spawn listener failed: {error}"))?;
        Ok(PrimaryGuard {
            stop,
            pipe_name: pipe_name.to_owned(),
        })
    }
}

#[cfg(not(windows))]
fn start_listener(_pipe_name: &str) -> Result<PrimaryGuard, String> {
    Err("single-instance hosting is only supported on Windows".to_owned())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::platform::cli::OpenTarget;
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn unique_pipe(label: &str) -> String {
        format!(
            "\\\\.\\pipe\\nova-test-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )
    }

    fn wait_for_request(timeout: Duration) -> Option<LaunchRequest> {
        let start = std::time::Instant::now();
        while start.elapsed() < timeout {
            let mut pending = take_pending();
            if !pending.is_empty() {
                return pending.pop();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }

    #[test]
    fn forwards_requests_to_the_primary_instance() {
        let pipe = unique_pipe("forward");
        let request = LaunchRequest {
            targets: vec![OpenTarget::Goto {
                path: PathBuf::from(r"C:\work\main.rs"),
                line: 12,
                column: 3,
            }],
            ..Default::default()
        };
        let role = claim_or_forward(&pipe, &request).unwrap();
        assert!(matches!(role, InstanceRole::Primary(_)));
        let forwarded = LaunchRequest {
            targets: vec![OpenTarget::Path(PathBuf::from(r"C:\work\other.rs"))],
            ..Default::default()
        };
        let second = claim_or_forward(&pipe, &forwarded).unwrap();
        assert!(matches!(second, InstanceRole::Forwarded));
        let received = wait_for_request(Duration::from_secs(3)).expect("forwarded request");
        assert_eq!(received.targets, forwarded.targets);
        drop(role);
    }
}
