use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::platform::logging;

#[derive(Clone, Debug)]
struct CrashState {
    data_dir: PathBuf,
    local_dumps: bool,
}

static STATE: OnceLock<Mutex<CrashState>> = OnceLock::new();
const MAX_REPORTS: usize = 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CrashReport {
    pub timestamp: String,
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub pid: u32,
    pub thread: String,
    pub message: String,
    pub location: Option<String>,
    pub backtrace: String,
    pub log_tail: Vec<String>,
    pub dump: Option<String>,
    #[serde(default)]
    pub uploaded: bool,
}

pub(crate) fn configure(
    data_dir: &Path,
    local_dumps: bool,
    _upload_opt_in: bool,
    _upload_endpoint: Option<&str>,
) {
    let state = CrashState {
        data_dir: data_dir.to_path_buf(),
        local_dumps,
    };
    if STATE.get().is_none() {
        let _ = STATE.set(Mutex::new(state));
    } else if let Some(existing) = STATE.get() {
        *existing.lock().unwrap_or_else(|poison| poison.into_inner()) = state;
    }
}

fn crash_state() -> CrashState {
    if let Some(state) = STATE.get() {
        return state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
    }
    let data_dir = crate::platform::paths::data_dir().unwrap_or_else(|_| std::env::temp_dir().join("Nova"));
    CrashState {
        data_dir,
        local_dumps: true,
    }
}

pub(crate) fn crash_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("crashes")
}

pub(crate) fn record_panic(info: &std::panic::PanicHookInfo<'_>) -> Option<PathBuf> {
    let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "non-string panic payload".to_owned()
    };
    let location = info
        .location()
        .map(|location| format!("{}:{}:{}", location.file(), location.line(), location.column()));
    let thread = std::thread::current()
        .name()
        .unwrap_or("unnamed")
        .to_owned();
    let backtrace = std::backtrace::Backtrace::force_capture().to_string();
    let state = crash_state();
    let report = write_report(
        &state.data_dir,
        state.local_dumps,
        &message,
        location.as_deref(),
        &thread,
        &backtrace,
    );
    if let Ok(path) = &report {
        logging::error("crash", &format!("panic recorded at {}", path.display()));
    }
    report.ok()
}

pub(crate) fn write_report(
    data_dir: &Path,
    write_dump: bool,
    message: &str,
    location: Option<&str>,
    thread: &str,
    backtrace: &str,
) -> Result<PathBuf, String> {
    let dir = crash_dir(data_dir);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let stamp = logging::file_stamp();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() % 1000)
        .unwrap_or(0);
    let pid = std::process::id();
    let stem = format!("crash-{stamp}-{millis:03}-{pid}");
    let dump_name = write_dump
        .then(|| format!("{stem}.dmp"))
        .filter(|name| write_minidump(&dir.join(name)));
    let report = CrashReport {
        timestamp: logging::now_iso(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        pid,
        thread: thread.to_owned(),
        message: logging::redact_text(message),
        location: location.map(logging::redact_text),
        backtrace: logging::redact_text(backtrace),
        log_tail: logging::recent_lines(&data_dir.join("logs"), 40),
        dump: dump_name,
        uploaded: false,
    };
    let report_path = dir.join(format!("{stem}.json"));
    let bytes = serde_json::to_vec_pretty(&report).map_err(|error| error.to_string())?;
    fs::write(&report_path, bytes).map_err(|error| error.to_string())?;
    prune_reports(&dir, MAX_REPORTS);
    Ok(report_path)
}

fn prune_reports(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut stems: Vec<(String, PathBuf)> = entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                Some((path.file_stem()?.to_string_lossy().into_owned(), path))
            } else {
                None
            }
        })
        .collect();
    stems.sort_by(|a, b| a.0.cmp(&b.0));
    if stems.len() <= keep {
        return;
    }
    let overflow = stems.len() - keep;
    for (stem, path) in stems.into_iter().take(overflow) {
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(dir.join(format!("{stem}.dmp")));
        let _ = fs::remove_file(dir.join(format!("{stem}.uploaded")));
    }
}

pub(crate) fn report_files(data_dir: &Path) -> Vec<PathBuf> {
    let dir = crash_dir(data_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    files
}

pub(crate) fn report_count(data_dir: &Path) -> usize {
    report_files(data_dir)
        .iter()
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .count()
}

pub(crate) fn latest_summary(data_dir: &Path) -> Option<String> {
    let mut reports: Vec<PathBuf> = report_files(data_dir)
        .into_iter()
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    reports.sort();
    let latest = reports.last()?;
    let bytes = fs::read(latest).ok()?;
    let report: CrashReport = serde_json::from_slice(&bytes).ok()?;
    Some(format!(
        "{} at {} ({})",
        report.message,
        report.timestamp,
        report.location.unwrap_or_else(|| "unknown location".to_owned())
    ))
}

fn endpoint_allowed(endpoint: &str) -> bool {
    let trimmed = endpoint.trim();
    trimmed.starts_with("https://")
        && !trimmed.contains(char::is_whitespace)
        && trimmed.len() > "https://".len()
}

pub(crate) fn upload_pending(data_dir: &Path, opt_in: bool, endpoint: Option<&str>) -> usize {
    if !opt_in {
        return 0;
    }
    let Some(endpoint) = endpoint.filter(|value| endpoint_allowed(value)) else {
        return 0;
    };
    let mut uploaded = 0;
    let files = report_files(data_dir);
    for path in files {
        if uploaded >= 3 {
            break;
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if path.with_extension("uploaded").is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let mut command = std::process::Command::new("curl");
        command
            .args(["-fsS", "--max-time", "20", "-X", "POST", "-F"])
            .arg(format!("report=@{file_name}"));
        let dump = path.with_extension("dmp");
        if dump.is_file() {
            if let Some(dump_name) = dump.file_name().and_then(|name| name.to_str()) {
                command
                    .arg("-F")
                    .arg(format!("dump=@{dump_name}"));
            }
        }
        command.current_dir(path.parent().unwrap_or(Path::new(".")));
        command.arg(endpoint);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        match command.output() {
            Ok(output) if output.status.success() => {
                let _ = fs::write(path.with_extension("uploaded"), b"uploaded\n");
                uploaded += 1;
            }
            Ok(output) => {
                logging::warn(
                    "crash",
                    &format!(
                        "crash upload failed with status {}: {}",
                        output.status,
                        logging::redact_text(&String::from_utf8_lossy(&output.stderr))
                    ),
                );
            }
            Err(error) => {
                logging::warn("crash", &format!("crash upload could not start curl: {error}"));
            }
        }
    }
    uploaded
}

#[cfg(windows)]
fn write_minidump(path: &Path) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CREATE_ALWAYS, CreateFileW, FILE_ATTRIBUTE_NORMAL,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::{MiniDumpNormal, MiniDumpWriteDump};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};

    let wide_path = crate::platform::windows::wide(&path.to_string_lossy());
    unsafe {
        let handle = CreateFileW(
            wide_path.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return false;
        }
        let ok = MiniDumpWriteDump(
            GetCurrentProcess(),
            GetCurrentProcessId(),
            handle,
            MiniDumpNormal,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        CloseHandle(handle);
        ok != 0
    }
}

#[cfg(not(windows))]
fn write_minidump(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-crash-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_redacted_crash_reports_with_optional_dumps() {
        let dir = temp_dir("report");
        let path = write_report(
            &dir,
            false,
            "boom with password=hunter2 and Bearer abcdef123456",
            Some("src/main.rs:10:2"),
            "main",
            "stack trace token=secretvalue",
        )
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[REDACTED]"));
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("abcdef123456"));
        assert!(!text.contains("secretvalue"));
        let report: CrashReport = serde_json::from_str(&text).unwrap();
        assert!(report.dump.is_none());
        assert_eq!(report_count(&dir), 1);
        assert!(latest_summary(&dir).unwrap().contains("boom"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upload_endpoint_requires_https_and_opt_in() {
        assert!(endpoint_allowed("https://crash.example.com/report"));
        assert!(!endpoint_allowed("http://crash.example.com/report"));
        assert!(!endpoint_allowed("https://bad endpoint"));
        let dir = temp_dir("upload");
        assert_eq!(upload_pending(&dir, false, Some("https://crash.example.com")), 0);
        assert_eq!(upload_pending(&dir, true, Some("http://insecure.example.com")), 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
