use std::{
    collections::BTreeMap,
    ffi::c_void,
    fs::File,
    io::{self, Read, Write},
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, SendError, Sender},
    },
    thread,
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0},
    Security::SECURITY_ATTRIBUTES,
    System::{
        Console::{COORD, HPCON},
        Pipes::CreatePipe,
        Threading::{
            CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
            PROCESS_INFORMATION,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, ResumeThread, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

pub(super) enum PtyRequest {
    Write(Vec<u8>),
    Resize { cols: u16, rows: u16 },
    Shutdown,
}

pub(super) enum PtyEvent {
    Started(u32),
    Output(Vec<u8>),
    Exited(Option<i32>),
    Closed,
    Error(String),
}

#[derive(Clone, Default)]
pub(super) struct PtyWake {
    context: Arc<Mutex<Option<eframe::egui::Context>>>,
}

impl PtyWake {
    pub(super) fn set(&self, context: Option<eframe::egui::Context>) {
        if let Ok(mut guard) = self.context.lock() {
            *guard = context;
        }
    }

    pub(super) fn notify(&self) {
        let context = self
            .context
            .lock()
            .ok()
            .and_then(|guard| guard.as_ref().cloned());
        if let Some(context) = context {
            context.request_repaint();
        }
    }
}

#[derive(Clone)]
struct WakingSender {
    sender: Sender<PtyEvent>,
    wake: PtyWake,
}

impl WakingSender {
    fn send(&self, event: PtyEvent) -> Result<(), SendError<PtyEvent>> {
        let result = self.sender.send(event);
        self.wake.notify();
        result
    }
}

struct PseudoConsole(HPCON);

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        if let Ok(api) = super::conpty_runtime::api() {
            unsafe { (api.close)(self.0) };
        }
    }
}

struct AttributeList(*mut c_void);

impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

struct PtyProcess {
    job: OwnedHandle,
    process: OwnedHandle,
    pseudo: PseudoConsole,
    input: File,
    pid: u32,
}

impl Drop for PtyProcess {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(
                self.job.as_raw_handle(),
                1,
            );
            WaitForSingleObject(self.process.as_raw_handle(), 1000);
        }
    }
}

impl PtyProcess {
    fn spawn(
        directory: Option<&Path>,
        cols: u16,
        rows: u16,
        command_line: &str,
        env: &BTreeMap<String, String>,
        events: &WakingSender,
    ) -> Result<Self, String> {
        let api = super::conpty_runtime::api()?;
        let (input_read, input_write) = create_pipe()?;
        let (output_read, output_write) = create_pipe()?;
        for handle in [input_write.as_raw_handle(), output_read.as_raw_handle()] {
            if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
                return Err(format!(
                    "Could not configure terminal pipe handles: {}",
                    io::Error::last_os_error()
                ));
            }
        }

        let size = COORD {
            X: cols.clamp(2, 1000) as i16,
            Y: rows.clamp(1, 500) as i16,
        };
        let mut raw_console = 0;
        let result = unsafe {
            (api.create)(
                size,
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                0,
                &mut raw_console,
            )
        };
        if result < 0 {
            return Err(format!(
                "Could not create terminal pseudo console with the bundled ConPTY runtime (HRESULT 0x{:08X})",
                result as u32
            ));
        }
        let pseudo = PseudoConsole(raw_console);

        let mut attribute_size = 0usize;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut attribute_size);
        }
        if attribute_size == 0 {
            return Err("Could not determine ConPTY attribute list size".into());
        }
        let mut attribute_buffer = vec![0usize; attribute_size.div_ceil(size_of::<usize>())];
        let attribute_pointer = attribute_buffer.as_mut_ptr().cast::<c_void>();
        if unsafe {
            InitializeProcThreadAttributeList(attribute_pointer, 1, 0, &mut attribute_size)
        } == 0
        {
            return Err(format!(
                "Could not initialize ConPTY attributes: {}",
                io::Error::last_os_error()
            ));
        }
        let attributes = AttributeList(attribute_pointer);
        if unsafe {
            UpdateProcThreadAttribute(
                attributes.0,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                pseudo.0 as *const c_void,
                size_of::<HPCON>(),
                null_mut(),
                std::ptr::null(),
            )
        } == 0
        {
            return Err(format!(
                "Could not attach ConPTY to the process: {}",
                io::Error::last_os_error()
            ));
        }

        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = null_mut();
        startup.StartupInfo.hStdOutput = null_mut();
        startup.StartupInfo.hStdError = null_mut();
        startup.lpAttributeList = attributes.0;
        let command = if command_line.trim().is_empty() {
            "powershell.exe -NoLogo"
        } else {
            command_line.trim()
        };
        let mut command_line: Vec<u16> = command
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let directory_wide: Option<Vec<u16>> = directory.map(|path| {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        });
        let directory_pointer = directory_wide
            .as_ref()
            .map_or(std::ptr::null(), |line| line.as_ptr());
        let environment = build_environment_block(env);
        let environment_pointer = if environment.is_empty() {
            std::ptr::null()
        } else {
            environment.as_ptr().cast::<c_void>()
        };
        let creation_flags = EXTENDED_STARTUPINFO_PRESENT
            | CREATE_SUSPENDED
            | if environment.is_empty() { 0 } else { 0x0000_0400 };
        let mut process_info = PROCESS_INFORMATION::default();
        let created = unsafe {
            CreateProcessW(
                std::ptr::null(),
                command_line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                creation_flags,
                environment_pointer,
                directory_pointer,
                &startup.StartupInfo,
                &mut process_info,
            )
        };
        if created == 0 {
            return Err(format!(
                "Could not start terminal shell in ConPTY: {}",
                io::Error::last_os_error()
            ));
        }
        let thread_handle = unsafe { OwnedHandle::from_raw_handle(process_info.hThread) };
        let process_handle = unsafe { OwnedHandle::from_raw_handle(process_info.hProcess) };
        let job = match super::create_process_job_handle(process_handle.as_raw_handle()) {
            Ok(job) => job,
            Err(error) => {
                unsafe { TerminateProcess(process_handle.as_raw_handle(), 1) };
                return Err(format!(
                    "Could not safely manage terminal processes: {error}"
                ));
            }
        };
        if unsafe { ResumeThread(thread_handle.as_raw_handle()) } == u32::MAX {
            return Err(format!(
                "Could not resume terminal shell: {}",
                io::Error::last_os_error()
            ));
        }
        drop(thread_handle);
        drop(attributes);
        drop(input_read);
        drop(output_write);

        let mut output = unsafe { File::from_raw_handle(output_read.into_raw_handle()) };
        let output_events = events.clone();
        thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match output.read(&mut buffer) {
                    Ok(0) => {
                        let _ = output_events.send(PtyEvent::Closed);
                        break;
                    }
                    Ok(count) => {
                        if output_events
                            .send(PtyEvent::Output(buffer[..count].to_vec()))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        let _ = output_events.send(PtyEvent::Error(format!(
                            "Could not read terminal output: {error}"
                        )));
                        break;
                    }
                }
            }
        });
        let input = unsafe { File::from_raw_handle(input_write.into_raw_handle()) };

        Ok(Self {
            job,
            process: process_handle,
            pseudo,
            input,
            pid: process_info.dwProcessId,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.input.write_all(bytes)?;
        self.input.flush()
    }

    fn resize(&self, cols: u16, rows: u16) {
        let size = COORD {
            X: cols.clamp(2, 1000) as i16,
            Y: rows.clamp(1, 500) as i16,
        };
        if let Ok(api) = super::conpty_runtime::api() {
            unsafe { (api.resize)(self.pseudo.0, size) };
        }
    }

    fn pid(&self) -> u32 {
        self.pid
    }

    fn has_exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }

    fn exit_code(&self) -> Option<i32> {
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
            return None;
        }
        Some(code as i32)
    }
}

fn build_environment_block(overrides: &BTreeMap<String, String>) -> Vec<u16> {
    if overrides.is_empty() {
        return Vec::new();
    }
    let mut merged: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (key, value) in std::env::vars() {
        merged.insert(key.to_ascii_uppercase(), (key, value));
    }
    for (key, value) in overrides {
        if key.is_empty() || key.contains('\0') || value.contains('\0') {
            continue;
        }
        let normalized = key.to_ascii_uppercase();
        let original = merged
            .get(&normalized)
            .map(|(existing, _)| existing.clone())
            .unwrap_or_else(|| key.clone());
        merged.insert(normalized, (original, value.clone()));
    }
    let mut block = Vec::new();
    for (_, (key, value)) in merged {
        let entry = format!("{key}={value}");
        block.extend(entry.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

fn create_pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    let mut read: HANDLE = null_mut();
    let mut write: HANDLE = null_mut();
    if unsafe { CreatePipe(&mut read, &mut write, &attributes, 0) } == 0 {
        return Err(format!(
            "Could not create terminal pipe: {}",
            io::Error::last_os_error()
        ));
    }
    let read = unsafe { OwnedHandle::from_raw_handle(read) };
    let write = unsafe { OwnedHandle::from_raw_handle(write) };
    Ok((read, write))
}

pub(super) fn spawn_worker(
    requests: Receiver<PtyRequest>,
    events: Sender<PtyEvent>,
    directory: Option<PathBuf>,
    cols: u16,
    rows: u16,
    command_line: String,
    env: BTreeMap<String, String>,
    wake: PtyWake,
) {
    let events = WakingSender { sender: events, wake };
    thread::spawn(move || {
        let mut process = match PtyProcess::spawn(
            directory.as_deref(),
            cols,
            rows,
            &command_line,
            &env,
            &events,
        ) {
            Ok(process) => process,
            Err(error) => {
                let _ = events.send(PtyEvent::Error(error));
                return;
            }
        };
        let _ = events.send(PtyEvent::Started(process.pid()));
        loop {
            match requests.recv_timeout(Duration::from_millis(80)) {
                Ok(PtyRequest::Write(bytes)) => {
                    if let Err(error) = process.write(&bytes) {
                        if !process.has_exited() {
                            let _ = events.send(PtyEvent::Error(format!(
                                "Could not write to terminal: {error}"
                            )));
                        }
                        break;
                    }
                }
                Ok(PtyRequest::Resize { cols, rows }) => process.resize(cols, rows),
                Ok(PtyRequest::Shutdown) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if process.has_exited() {
                let _ = events.send(PtyEvent::Exited(process.exit_code()));
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Instant,
    };

    #[test]
    fn pty_events_wake_the_attached_ui_context() {
        let context = eframe::egui::Context::default();
        let wakeups = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&wakeups);
        context.set_repaint_observer(move |_| {
            observed.fetch_add(1, Ordering::Relaxed);
        });
        let wake = PtyWake::default();
        wake.set(Some(context));
        let (sender, receiver) = std::sync::mpsc::channel();
        let events = WakingSender {
            sender,
            wake: wake.clone(),
        };
        events.send(PtyEvent::Closed).unwrap();
        assert!(matches!(receiver.try_recv(), Ok(PtyEvent::Closed)));
        assert_eq!(wakeups.load(Ordering::Relaxed), 1);
        wake.set(None);
        events.send(PtyEvent::Closed).unwrap();
        assert!(matches!(receiver.try_recv(), Ok(PtyEvent::Closed)));
        assert_eq!(wakeups.load(Ordering::Relaxed), 1);
    }

    struct PtyOutput {
        bytes: Vec<u8>,
        exit_code: Option<i32>,
        closed: bool,
        timed_out: bool,
    }

    fn temp_directory(tag: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "nova-pty-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    fn spawn(
        directory: &Path,
        cols: u16,
        rows: u16,
        command: &str,
        env: BTreeMap<String, String>,
    ) -> (Sender<PtyRequest>, Receiver<PtyEvent>) {
        let (request_sender, request_receiver) = std::sync::mpsc::channel();
        let (event_sender, event_receiver) = std::sync::mpsc::channel();
        spawn_worker(
            request_receiver,
            event_sender,
            Some(directory.to_path_buf()),
            cols,
            rows,
            command.to_owned(),
            env,
            PtyWake::default(),
        );
        (request_sender, event_receiver)
    }

    fn collect_until_exit(
        events: &Receiver<PtyEvent>,
        timeout: Duration,
        stop_on_closed: bool,
    ) -> PtyOutput {
        let deadline = Instant::now() + timeout;
        let mut output = PtyOutput {
            bytes: Vec::new(),
            exit_code: None,
            closed: false,
            timed_out: false,
        };
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                output.timed_out = true;
                break;
            }
            match events.recv_timeout(remaining.min(Duration::from_millis(80))) {
                Ok(PtyEvent::Started(_)) => {}
                Ok(PtyEvent::Output(bytes)) => output.bytes.extend_from_slice(&bytes),
                Ok(PtyEvent::Exited(code)) => {
                    output.exit_code = code;
                    if !stop_on_closed {
                        break;
                    }
                }
                Ok(PtyEvent::Closed) => {
                    output.closed = true;
                    if output.exit_code.is_some() || !stop_on_closed {
                        break;
                    }
                }
                Ok(PtyEvent::Error(error)) => panic!("pty error: {error}"),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if !stop_on_closed && output.exit_code.is_some() {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        output
    }

    fn powershell_script_command(script: &Path) -> String {
        format!(
            "powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
            script.display()
        )
    }

    fn process_handle_count() -> u32 {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let mut handles = 0;
        let ok = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) };
        assert!(
            ok != 0,
            "GetProcessHandleCount failed: {}",
            io::Error::last_os_error()
        );
        handles
    }

    fn cycle_pseudo_console() {
        let (input_read, input_write) = create_pipe().unwrap();
        let (output_read, output_write) = create_pipe().unwrap();
        for handle in [input_write.as_raw_handle(), output_read.as_raw_handle()] {
            assert_ne!(
                unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) },
                0
            );
        }
        let api = crate::terminal::conpty_runtime::api().unwrap();
        let mut raw_console = 0;
        let result = unsafe {
            (api.create)(
                COORD { X: 80, Y: 24 },
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                0,
                &mut raw_console,
            )
        };
        assert!(
            result >= 0,
            "ConPTY create failed with HRESULT 0x{:08X}",
            result as u32
        );
        drop(PseudoConsole(raw_console));
        drop(input_read);
        drop(output_write);
        drop(output_read);
        drop(input_write);
    }

    #[test]
    fn conpty_pseudo_console_cycles_do_not_leak_handles() {
        for _ in 0..4 {
            cycle_pseudo_console();
        }
        let before = process_handle_count();
        for _ in 0..24 {
            cycle_pseudo_console();
        }
        let after = process_handle_count();
        assert!(
            after <= before + 4,
            "handle count grew across ConPTY cycles: before={before} after={after}"
        );
    }

    #[test]
    fn conpty_streams_unicode_ansi_env_and_reports_exit_code() {
        let directory = temp_directory("unicode");
        let script = directory.join("emit.ps1");
        std::fs::write(
            &script,
            "$hello = ([char]0x68)+([char]0xE9)+([char]0x6C)+([char]0x6C)+([char]0x6F)+([char]0x2D)+([char]0x4E16)+([char]0x754C)\r\n\
             Write-Output ('UNICODE=' + $hello)\r\n\
             $esc = [char]27\r\n\
             Write-Output ($esc + '[32mGREEN' + $esc + '[0m')\r\n\
             Write-Output ('ENV=' + $env:NOVA_PTY_TEST)\r\n\
             exit 7\r\n",
        )
        .unwrap();
        let (requests, events) = spawn(
            &directory,
            80,
            24,
            &powershell_script_command(&script),
            BTreeMap::from([
                ("NOVA_PTY_TEST".to_owned(), "from-env".to_owned()),
                ("nova_pty_lower".to_owned(), "lower-ok".to_owned()),
            ]),
        );
        let output = collect_until_exit(&events, Duration::from_secs(25), true);
        let text = String::from_utf8_lossy(&output.bytes);
        assert!(!output.timed_out);
        assert_eq!(output.exit_code, Some(7));
        assert!(output.closed);
        assert!(text.contains("UNICODE=héllo-世界"), "{text:?}");
        assert!(text.contains("\x1b[32m"), "{text:?}");
        assert!(text.contains("GREEN"), "{text:?}");
        assert!(text.contains("ENV=from-env"), "{text:?}");
        drop(requests);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn conpty_resize_updates_console_dimensions() {
        let directory = temp_directory("resize");
        let script = directory.join("size.ps1");
        std::fs::write(
            &script,
            "Write-Output 'NOVA_READY_MARKER'\r\n\
             $deadline = (Get-Date).AddSeconds(5)\r\n\
             while ([Console]::WindowWidth -ne 96 -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 100 }\r\n\
             Write-Output ('SIZE=' + [Console]::WindowWidth + 'x' + [Console]::WindowHeight)\r\n\
             exit 0\r\n",
        )
        .unwrap();
        let (requests, events) = spawn(
            &directory,
            80,
            24,
            &powershell_script_command(&script),
            BTreeMap::new(),
        );
        let deadline = Instant::now() + Duration::from_secs(25);
        let mut bytes = Vec::new();
        let mut exit_code = None;
        let mut closed = false;
        let mut sent_resize = false;
        while Instant::now() < deadline {
            match events.recv_timeout(Duration::from_millis(80)) {
                Ok(PtyEvent::Started(_)) => {}
                Ok(PtyEvent::Output(chunk)) => {
                    bytes.extend_from_slice(&chunk);
                    if !sent_resize
                        && String::from_utf8_lossy(&bytes).contains("NOVA_READY_MARKER")
                    {
                        requests
                            .send(PtyRequest::Resize { cols: 96, rows: 30 })
                            .unwrap();
                        sent_resize = true;
                    }
                }
                Ok(PtyEvent::Exited(code)) => exit_code = code,
                Ok(PtyEvent::Closed) => closed = true,
                Ok(PtyEvent::Error(error)) => panic!("pty error: {error}"),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if exit_code.is_some() && closed {
                break;
            }
        }
        let text = String::from_utf8_lossy(&bytes);
        assert!(sent_resize, "{text:?}");
        assert_eq!(exit_code, Some(0), "{text:?}");
        assert!(text.contains("SIZE=96x30"), "{text:?}");
        drop(requests);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn conpty_shutdown_terminates_descendant_process_tree() {
        let directory = temp_directory("tree");
        let child_script = directory.join("child.ps1");
        std::fs::write(
            &child_script,
            "Start-Sleep -Seconds 2\r\n\
             Set-Content -Path (Join-Path $PSScriptRoot 'leaked.txt') -Value 'leaked'\r\n",
        )
        .unwrap();
        let parent_script = directory.join("parent.ps1");
        std::fs::write(
            &parent_script,
            "Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoLogo','-NoProfile','-ExecutionPolicy','Bypass','-File',('\"' + (Join-Path $PSScriptRoot 'child.ps1') + '\"')) -WindowStyle Hidden\r\n\
             Start-Sleep -Milliseconds 700\r\n\
             Set-Content -Path (Join-Path $PSScriptRoot 'child-started.txt') -Value 'started'\r\n\
             Start-Sleep -Seconds 30\r\n",
        )
        .unwrap();
        let (requests, events) = spawn(
            &directory,
            80,
            24,
            &powershell_script_command(&parent_script),
            BTreeMap::new(),
        );
        let started = directory.join("child-started.txt");
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline && !started.exists() {
            let _ = events.recv_timeout(Duration::from_millis(50));
        }
        assert!(started.exists(), "child process did not start in time");
        requests.send(PtyRequest::Shutdown).unwrap();
        std::thread::sleep(Duration::from_millis(2600));
        let leaked = directory.join("leaked.txt");
        assert!(
            !leaked.exists(),
            "descendant process survived job termination and wrote {}",
            leaked.display()
        );
        drop(requests);
        let _ = std::fs::remove_dir_all(&directory);
    }
}
