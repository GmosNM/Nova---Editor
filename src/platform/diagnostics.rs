use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

use crate::platform::{crash, logging};

const MAX_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_DUMP_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CRASH_FILES: usize = 12;

pub(crate) fn summary(data_dir: &Path) -> String {
    let mut lines = Vec::new();
    lines.push("Nova diagnostics".to_owned());
    lines.push(format!("Version: {}", env!("CARGO_PKG_VERSION")));
    lines.push(format!("Generated: {}", logging::now_iso()));
    lines.push(format!(
        "OS: {} {}",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    lines.push(format!("Data directory: {}", data_dir.display()));
    lines.push(format!(
        "Portable mode: {}",
        if crate::platform::paths::portable() { "yes" } else { "no" }
    ));
    if let Some(config) = read_config(data_dir) {
        if let Some(theme) = config.get("theme").and_then(Value::as_str) {
            lines.push(format!("Theme: {theme}"));
        }
        if let Some(version) = config.get("settings_version").and_then(Value::as_u64) {
            lines.push(format!("Settings version: {version}"));
        }
        if let Some(locale) = config
            .get("ui")
            .and_then(|ui| ui.get("locale"))
            .and_then(Value::as_str)
        {
            lines.push(format!("Locale: {locale}"));
        }
        if let Some(scale) = config
            .get("ui")
            .and_then(|ui| ui.get("ui_scale"))
            .and_then(Value::as_f64)
        {
            lines.push(format!("UI scale: {scale:.2}"));
        }
        if let Some(channel) = config
            .get("updates")
            .and_then(|updates| updates.get("channel"))
            .and_then(Value::as_str)
        {
            lines.push(format!("Update channel: {channel}"));
        }
        if let Some(endpoint) = config
            .get("diagnostics")
            .and_then(|diagnostics| diagnostics.get("upload_endpoint"))
            .and_then(Value::as_str)
        {
            lines.push(format!(
                "Crash upload endpoint configured: {}",
                if endpoint.trim().is_empty() { "no" } else { "yes" }
            ));
        }
    } else {
        lines.push("Config file: not found or unreadable".to_owned());
    }
    let log_files = logging::log_files(&data_dir.join("logs"));
    let log_bytes: u64 = log_files
        .iter()
        .filter_map(|path| fs::metadata(path).ok().map(|meta| meta.len()))
        .sum();
    lines.push(format!(
        "Log files: {} ({} bytes)",
        log_files.len(),
        log_bytes
    ));
    lines.push(format!(
        "Crash reports: {}",
        crash::report_count(data_dir)
    ));
    if let Some(latest) = crash::latest_summary(data_dir) {
        lines.push(format!("Latest crash: {}", logging::redact_text(&latest)));
    }
    let extensions = installed_extensions(data_dir);
    lines.push(format!("Installed extensions: {}", extensions.len()));
    for extension in extensions {
        lines.push(format!("  - {extension}"));
    }
    lines.join("\n")
}

pub(crate) fn copy_text(data_dir: &Path) -> String {
    let mut output = summary(data_dir);
    output.push_str("\n\nRecent log lines:\n");
    for line in logging::recent_lines(&data_dir.join("logs"), 80) {
        output.push_str(&logging::redact_text(&line));
        output.push('\n');
    }
    output
}

pub(crate) fn default_bundle_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("diagnostics")
        .join(format!("nova-diagnostics-{}.zip", logging::file_stamp()))
}

pub(crate) fn export_bundle(data_dir: &Path, output: Option<&Path>) -> Result<PathBuf, String> {
    let destination = match output.filter(|path| !path.as_os_str().is_empty()) {
        Some(path) if path.is_dir() => path.join(format!("nova-diagnostics-{}.zip", logging::file_stamp())),
        Some(path) => path.to_path_buf(),
        None => default_bundle_path(data_dir),
    };
    write_bundle(data_dir, &destination)?;
    Ok(destination)
}

pub(crate) fn write_bundle(data_dir: &Path, destination: &Path) -> Result<(), String> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0usize;

    let mut diagnostics = summary(data_dir);
    diagnostics.push_str("\n\nRecent log lines:\n");
    for line in logging::recent_lines(&data_dir.join("logs"), 200) {
        diagnostics.push_str(&logging::redact_text(&line));
        diagnostics.push('\n');
    }
    entries.push(("diagnostics.txt".to_owned(), diagnostics.into_bytes()));

    let env_lines = logging::redacted_env_snapshot(&[
        "OS",
        "PROCESSOR_ARCHITECTURE",
        "NOVA_PORTABLE",
        "LANG",
        "LC_ALL",
        "LC_MESSAGES",
    ]);
    let mut env_text = format!(
        "os={}\narch={}\nversion={}\n",
        std::env::consts::OS,
        std::env::consts::ARCH,
        env!("CARGO_PKG_VERSION")
    );
    for (key, value) in env_lines {
        env_text.push_str(&format!("{key}={value}\n"));
    }
    entries.push(("environment.txt".to_owned(), env_text.into_bytes()));

    if let Some(config) = read_config(data_dir) {
        let redacted = redact_json(&config);
        let bytes = serde_json::to_vec_pretty(&redacted).unwrap_or_else(|_| b"{}".to_vec());
        entries.push(("config.redacted.json".to_owned(), bytes));
    }

    for path in logging::log_files(&data_dir.join("logs")) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Ok(bytes) = read_capped(&path, MAX_LOG_FILE_BYTES) {
            let text = logging::redact_text(&String::from_utf8_lossy(&bytes));
            entries.push((format!("logs/{name}"), text.into_bytes()));
        }
    }

    let mut crash_files = crash::report_files(data_dir);
    crash_files.sort();
    let keep_from = crash_files.len().saturating_sub(MAX_CRASH_FILES);
    for path in crash_files.into_iter().skip(keep_from) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            if let Ok(bytes) = read_capped(&path, MAX_LOG_FILE_BYTES) {
                let text = logging::redact_text(&String::from_utf8_lossy(&bytes));
                entries.push((format!("crashes/{name}"), text.into_bytes()));
            }
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("dmp") {
            if let Ok(bytes) = read_capped(&path, MAX_DUMP_FILE_BYTES) {
                entries.push((format!("crashes/{name}"), bytes));
            }
        }
    }

    let extensions = installed_extensions(data_dir);
    entries.push((
        "extensions.txt".to_owned(),
        extensions.join("\n").into_bytes(),
    ));

    let manifest = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "generated": logging::now_iso(),
        "dataDir": data_dir.file_name().and_then(|name| name.to_str()).unwrap_or("Nova"),
    });
    entries.push((
        "manifest.json".to_owned(),
        serde_json::to_vec_pretty(&manifest).unwrap_or_default(),
    ));

    let mut filtered = Vec::new();
    for (name, bytes) in entries {
        if total + bytes.len() > MAX_BUNDLE_BYTES {
            continue;
        }
        total += bytes.len();
        filtered.push((name, bytes));
    }

    if let Some(parent) = destination.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let archive = build_stored_zip(&filtered);
    fs::write(destination, archive).map_err(|error| error.to_string())
}

fn installed_extensions(data_dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(data_dir.join("extensions").join("installed")) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn read_config(data_dir: &Path) -> Option<Value> {
    let bytes = fs::read(data_dir.join("config.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn read_capped(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > max_bytes {
        use std::io::Read;
        let mut file = fs::File::open(path)?;
        let mut buffer = vec![0u8; max_bytes as usize];
        file.read_exact(&mut buffer)?;
        Ok(buffer)
    } else {
        fs::read(path)
    }
}

pub(crate) fn redact_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut output = serde_json::Map::new();
            for (key, child) in map {
                if logging::is_sensitive_key(key) {
                    output.insert(key.clone(), Value::String("[REDACTED]".to_owned()));
                } else {
                    output.insert(key.clone(), redact_json(child));
                }
            }
            Value::Object(output)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_json).collect()),
        Value::String(text) => Value::String(logging::redact_text(text)),
        other => other.clone(),
    }
}

fn dos_datetime() -> (u16, u16) {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = duration.as_secs();
    let days = (secs / 86_400) as i64;
    let day_secs = (secs % 86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    let year = (year.clamp(1980, 2107) - 1980) as u16;
    let date = (year << 9) | ((month as u16) << 5) | (day as u16);
    let time = (((day_secs / 3600) as u16) << 11)
        | ((((day_secs % 3600) / 60) as u16) << 5)
        | (((day_secs % 60) / 2) as u16);
    (time, date)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m as u32, d as u32)
}

fn build_stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut central = Vec::new();
    let (time, date) = dos_datetime();
    for (name, data) in entries {
        let name_bytes = name.replace('\\', "/").into_bytes();
        let crc = crc32fast::hash(data);
        let offset = archive.len() as u32;
        archive.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        archive.extend_from_slice(&20u16.to_le_bytes());
        archive.extend_from_slice(&0x0800u16.to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&time.to_le_bytes());
        archive.extend_from_slice(&date.to_le_bytes());
        archive.extend_from_slice(&crc.to_le_bytes());
        archive.extend_from_slice(&(data.len() as u32).to_le_bytes());
        archive.extend_from_slice(&(data.len() as u32).to_le_bytes());
        archive.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes());
        archive.extend_from_slice(&name_bytes);
        archive.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&time.to_le_bytes());
        central.extend_from_slice(&date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&name_bytes);
    }
    let central_offset = archive.len() as u32;
    let central_size = central.len() as u32;
    archive.extend_from_slice(&central);
    archive.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    archive.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    archive.extend_from_slice(&central_size.to_le_bytes());
    archive.extend_from_slice(&central_offset.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes());
    archive
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-diag-{label}-{}-{}",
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
    fn exported_bundle_is_a_redacted_stored_zip() {
        let dir = temp_dir("bundle");
        fs::create_dir_all(dir.join("logs")).unwrap();
        fs::write(
            dir.join("config.json"),
            r#"{"theme":"dark","api_key":"hunter2","nested":{"token":"abc12345"},"workspace":"C:\\demo"}"#,
        )
        .unwrap();
        fs::write(
            dir.join("logs").join("nova.log"),
            "{\"message\":\"Bearer abcdef123456\"}\n",
        )
        .unwrap();
        let output = dir.join("out").join("bundle.zip");
        write_bundle(&dir, &output).unwrap();
        let bytes = fs::read(&output).unwrap();
        assert_eq!(&bytes[..4], &0x0403_4b50u32.to_le_bytes());
        assert!(!String::from_utf8_lossy(&bytes).contains("hunter2"));
        assert!(!String::from_utf8_lossy(&bytes).contains("abc12345"));
        assert!(!String::from_utf8_lossy(&bytes).contains("abcdef123456"));
        assert!(String::from_utf8_lossy(&bytes).contains("diagnostics.txt"));
        assert!(String::from_utf8_lossy(&bytes).contains("config.redacted.json"));
        let summary = summary(&dir);
        assert!(summary.contains("Version:"));
        assert!(!summary.contains("hunter2"));
        let _ = fs::remove_dir_all(&dir);
    }
}
