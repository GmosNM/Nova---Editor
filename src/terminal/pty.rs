use std::{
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
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    thread,
    time::Duration,
};

use windows_sys::Win32::{
    Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0},
    Security::SECURITY_ATTRIBUTES,
    System::{
        Console::{
            COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
        },
        Pipes::CreatePipe,
        Threading::{
            CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList, PROCESS_INFORMATION,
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
    Output(Vec<u8>),
    Closed,
    Error(String),
}

struct PseudoConsole(HPCON);

impl Drop for PseudoConsole {
    fn drop(&mut self) {
        unsafe { ClosePseudoConsole(self.0) };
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
        events: &Sender<PtyEvent>,
    ) -> Result<Self, String> {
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
            CreatePseudoConsole(
                size,
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                0,
                &mut raw_console,
            )
        };
        if result < 0 {
            return Err(format!(
                "Could not create ConPTY (HRESULT 0x{:08X})",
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
        let mut process_info = PROCESS_INFORMATION::default();
        let created = unsafe {
            CreateProcessW(
                std::ptr::null(),
                command_line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED,
                std::ptr::null(),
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
        unsafe { ResizePseudoConsole(self.pseudo.0, size) };
    }

    fn has_exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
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
) {
    thread::spawn(move || {
        let mut process = match PtyProcess::spawn(
            directory.as_deref(),
            cols,
            rows,
            &command_line,
            &events,
        ) {
            Ok(process) => process,
            Err(error) => {
                let _ = events.send(PtyEvent::Error(error));
                return;
            }
        };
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
                break;
            }
        }
    });
}
