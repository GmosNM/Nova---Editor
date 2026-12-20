use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use regex::Regex;
use serde_json::{Map, Value, json};

struct LogState {
    dir: PathBuf,
    max_bytes: u64,
    keep_files: usize,
}

static STATE: OnceLock<Mutex<LogState>> = OnceLock::new();
static REDACTIONS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();

pub(crate) fn init(data_dir: &Path, max_bytes: u64, keep_files: usize) {
    let state = LogState {
        dir: data_dir.join("logs"),
        max_bytes: max_bytes.clamp(64 * 1024, 64 * 1024 * 1024),
        keep_files: keep_files.clamp(1, 32),
    };
    if let Err(error) = fs::create_dir_all(&state.dir) {
        let _ = error;
        return;
    }
    let _ = STATE.set(Mutex::new(state));
    log_fields(
        "info",
        "app",
        "logging initialized",
        &[
            ("version", env!("CARGO_PKG_VERSION")),
            ("portable", if crate::platform::paths::portable() { "true" } else { "false" }),
        ],
    );
}

pub(crate) fn update_rotation(max_bytes: u64, keep_files: usize) {
    if let Some(state) = STATE.get() {
        let mut state = state.lock().unwrap_or_else(|poison| poison.into_inner());
        state.max_bytes = max_bytes.clamp(64 * 1024, 64 * 1024 * 1024);
        state.keep_files = keep_files.clamp(1, 32);
    }
}

pub(crate) fn info(category: &str, message: &str) {
    log_fields("info", category, message, &[]);
}

pub(crate) fn warn(category: &str, message: &str) {
    log_fields("warn", category, message, &[]);
}

pub(crate) fn error(category: &str, message: &str) {
    log_fields("error", category, message, &[]);
}

pub(crate) fn log_fields(level: &str, category: &str, message: &str, fields: &[(&str, &str)]) {
    let Some(state) = STATE.get() else {
        return;
    };
    let (dir, max_bytes, keep_files) = {
        let state = state.lock().unwrap_or_else(|poison| poison.into_inner());
        (state.dir.clone(), state.max_bytes, state.keep_files)
    };
    let _ = append_entry(&dir, max_bytes, keep_files, level, category, message, fields);
}

fn timestamp_utc() -> (String, String) {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = (secs / 86_400) as i64;
    let day_secs = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;
    (
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z"),
        format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}"),
    )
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

pub(crate) fn file_stamp() -> String {
    timestamp_utc().1
}

pub(crate) fn now_iso() -> String {
    timestamp_utc().0
}

pub(crate) fn append_entry(
    dir: &Path,
    max_bytes: u64,
    keep_files: usize,
    level: &str,
    category: &str,
    message: &str,
    fields: &[(&str, &str)],
) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let (timestamp, _) = timestamp_utc();
    let mut field_map = Map::new();
    for (key, value) in fields {
        let value = if is_sensitive_key(key) {
            "[REDACTED]".to_owned()
        } else {
            redact_text(value)
        };
        field_map.insert(redact_text(key), Value::String(value));
    }
    let record = json!({
        "timestamp": timestamp,
        "level": level,
        "category": category,
        "message": redact_text(message),
        "fields": Value::Object(field_map),
    });
    let mut line = serde_json::to_string(&record).unwrap_or_else(|_| "{}".to_owned());
    line.push('\n');
    let path = dir.join("nova.log");
    if let Ok(metadata) = fs::metadata(&path) {
        if metadata.len() + line.len() as u64 > max_bytes.max(1024) {
            rotate_log(dir, keep_files)?;
        }
    }
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

fn rotate_log(dir: &Path, keep_files: usize) -> io::Result<()> {
    let path = dir.join("nova.log");
    if keep_files <= 1 {
        let _ = fs::remove_file(&path);
        return Ok(());
    }
    let oldest = dir.join(format!("nova.log.{keep_files}"));
    let _ = fs::remove_file(&oldest);
    for index in (1..keep_files).rev() {
        let from = dir.join(format!("nova.log.{index}"));
        let to = dir.join(format!("nova.log.{}", index + 1));
        if from.exists() {
            let _ = fs::remove_file(&to);
            let _ = fs::rename(&from, &to);
        }
    }
    let rotated = dir.join("nova.log.1");
    let _ = fs::remove_file(&rotated);
    fs::rename(&path, rotated)
}

pub(crate) fn log_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let current = dir.join("nova.log");
    if current.is_file() {
        files.push(current);
    }
    let mut index = 1;
    loop {
        let path = dir.join(format!("nova.log.{index}"));
        if !path.is_file() {
            break;
        }
        files.push(path);
        index += 1;
        if index > 64 {
            break;
        }
    }
    files
}

pub(crate) fn recent_lines(dir: &Path, limit: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for path in log_files(dir) {
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines() {
                lines.push(line.to_owned());
            }
        }
    }
    if lines.len() > limit {
        lines.split_off(lines.len() - limit)
    } else {
        lines
    }
}

pub(crate) fn is_sensitive_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    let normalized = lower.replace(['-', ' '], "_");
    [
        "api_key",
        "apikey",
        "token",
        "secret",
        "password",
        "passwd",
        "credential",
        "authorization",
        "cookie",
        "session",
        "private_key",
        "access_key",
        "master_key",
        "signing_key",
        "auth_key",
    ]
    .iter()
    .any(|needle| normalized.contains(needle))
}

fn redaction_rules() -> &'static [(Regex, &'static str)] {
    REDACTIONS.get_or_init(|| {
        let entries: Vec<(&str, &str)> = vec![
            (r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]{6,}", "$1[REDACTED]"),
            (r"(?i)(basic\s+)[A-Za-z0-9+/=]{6,}", "$1[REDACTED]"),
            (
                r"([A-Za-z][A-Za-z0-9+.-]*://)([^/\s:@]+):([^/\s@]+)@",
                "$1[REDACTED]@",
            ),
            (
                r"(?i)([?&](?:token|key|api_key|apikey|secret|password|passwd|pwd|access_token|auth|signature|sig)=)[^&\s#]+",
                "$1[REDACTED]",
            ),
            (
                r#"(?i)((?:api[_-]?key|access[_-]?token|refresh[_-]?token|token|secret|password|passwd|pwd|authorization|private[_-]?key|client[_-]?secret|session[_-]?id)["']?\s*[:=]\s*["']?)([^"'\s,;&}\]]+)"#,
                "$1[REDACTED]",
            ),
            (
                r"\b(sk-[A-Za-z0-9_-]{8,}|gh[pousr]_[A-Za-z0-9]{8,}|github_pat_[A-Za-z0-9_]{8,}|AKIA[0-9A-Z]{12,}|xox[baprs]-[A-Za-z0-9-]{8,}|AIza[0-9A-Za-z_-]{20,})\b",
                "[REDACTED]",
            ),
            (
                r"(?m)\b([A-Z][A-Z0-9_]*(?:KEY|TOKEN|SECRET|PASSWORD|PASSWD|CREDENTIAL|AUTH)[A-Z0-9_]*=)([^\s]+)",
                "$1[REDACTED]",
            ),
            (
                r"(?i)(-----BEGIN [A-Z ]*PRIVATE KEY-----)[\s\S]*?(-----END [A-Z ]*PRIVATE KEY-----)",
                "$1[REDACTED]$2",
            ),
        ];
        entries
            .into_iter()
            .filter_map(|(pattern, replacement)| {
                Regex::new(pattern)
                    .ok()
                    .map(|regex| (regex, replacement))
            })
            .collect()
    })
}

pub(crate) fn redact_text(input: &str) -> String {
    let mut output = input.to_owned();
    for (regex, replacement) in redaction_rules() {
        output = regex.replace_all(&output, *replacement).into_owned();
    }
    output
}

pub(crate) fn redacted_env_snapshot(keys: &[&str]) -> Vec<(String, String)> {
    keys.iter()
        .filter_map(|key| {
            std::env::var(key).ok().map(|value| {
                let value = if is_sensitive_key(key) {
                    "[REDACTED]".to_owned()
                } else {
                    redact_text(&value)
                };
                ((*key).to_owned(), value)
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-logging-{label}-{}-{}",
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
    fn redacts_tokens_urls_headers_and_environment_values() {
        let redacted = redact_text(
            "Authorization: Bearer abcdef123456 url https://user:pass@example.com/x?token=topsecret&ok=1 key=sk-abcdefghijk",
        );
        assert!(!redacted.contains("abcdef123456"));
        assert!(!redacted.contains("user:pass"));
        assert!(!redacted.contains("topsecret"));
        assert!(!redacted.contains("sk-abcdefghijk"));
        assert!(redacted.contains("[REDACTED]"));
        assert!(redacted.contains("ok=1"));
        assert!(is_sensitive_key("OPENAI_API_KEY"));
        assert!(is_sensitive_key("GITHUB_TOKEN"));
        assert!(!is_sensitive_key("workspace"));
    }

    #[test]
    fn appends_json_lines_and_rotates_logs() {
        let dir = temp_dir("rotate");
        for index in 0..12 {
            append_entry(
                &dir,
                1024,
                3,
                "info",
                "test",
                &format!("entry {index} message padding padding padding"),
                &[("password", "hunter2"), ("detail", "value")],
            )
            .unwrap();
        }
        let files = log_files(&dir);
        assert!(files.len() <= 3);
        assert!(files.len() >= 2);
        let lines = recent_lines(&dir, 4);
        assert!(!lines.is_empty());
        let joined = fs::read_to_string(dir.join("nova.log")).unwrap();
        assert!(joined.contains("\"password\":\"[REDACTED]\""));
        assert!(!joined.contains("hunter2"));
        let parsed: Value = serde_json::from_str(lines.last().unwrap()).unwrap();
        assert_eq!(parsed["category"], "test");
        let _ = fs::remove_dir_all(&dir);
    }
}
