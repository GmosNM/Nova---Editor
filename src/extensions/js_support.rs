use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value, json};

const MAX_WALK_ENTRIES: usize = 20_000;
const MAX_FIND_RESULTS: usize = 2_000;
const WALK_SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", ".nova", ".next"];

fn normalize_glob_pattern(pattern: &str) -> String {
    pattern
        .trim()
        .trim_matches('"')
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

fn push_glob_regex(pattern: &str, regex: &mut String) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        match ch {
            '*' => {
                if index + 1 < chars.len() && chars[index + 1] == '*' {
                    let mut next = index + 2;
                    if next < chars.len() && chars[next] == '/' {
                        next += 1;
                        regex.push_str("(?:.*/)?");
                    } else if next == chars.len() {
                        regex.push_str(".*");
                    } else {
                        regex.push_str(".*");
                    }
                    index = next;
                    continue;
                }
                regex.push_str("[^/]*");
            }
            '?' => regex.push_str("[^/]"),
            '{' => {
                if let Some(close) = chars[index + 1..].iter().position(|candidate| *candidate == '}')
                {
                    let end = index + 1 + close;
                    let inner: String = chars[index + 1..end].iter().collect();
                    let alternatives: Vec<&str> = inner.split(',').collect();
                    if alternatives.len() > 1 {
                        regex.push_str("(?:");
                        for (position, alternative) in alternatives.iter().enumerate() {
                            if position > 0 {
                                regex.push('|');
                            }
                            push_glob_regex(alternative.trim(), regex);
                        }
                        regex.push(')');
                        index = end + 1;
                        continue;
                    }
                }
                regex.push_str(r"\{");
            }
            '[' => {
                if let Some(close) = chars[index + 1..].iter().position(|candidate| *candidate == ']')
                {
                    let end = index + 1 + close;
                    let mut inner: String = chars[index + 1..end].iter().collect();
                    if let Some(stripped) = inner.strip_prefix('!') {
                        inner = format!("^{stripped}");
                    }
                    regex.push('[');
                    regex.push_str(&inner);
                    regex.push(']');
                    index = end + 1;
                    continue;
                }
                regex.push_str(r"\[");
            }
            other => {
                regex.push_str(&regex::escape(&other.to_string()));
            }
        }
        index += 1;
    }
}

/// Matches a Nova glob against a workspace-relative path using `/`.
pub fn glob_matches(pattern: &str, relative_path: &str) -> bool {
    let pattern = normalize_glob_pattern(pattern);
    if pattern.is_empty() {
        return true;
    }
    let relative = relative_path.replace('\\', "/");
    let relative = relative.trim_start_matches("./").trim_start_matches('/');
    let mut regex = String::from("^");
    let body = if !pattern.contains('/') && !pattern.starts_with("**") {
        regex.push_str("(?:.*/)?");
        pattern.as_str()
    } else {
        pattern.as_str()
    };
    push_glob_regex(body, &mut regex);
    regex.push('$');
    Regex::new(&format!("(?i){regex}"))
        .map(|compiled| compiled.is_match(relative))
        .unwrap_or(false)
}

pub fn glob_matches_any(patterns: &[String], relative_path: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| glob_matches(pattern, relative_path))
}

fn walk_files(root: &Path, output: &mut Vec<PathBuf>, limit: usize) {
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0usize;
    let mut dirs_visited = 0usize;
    while let Some(directory) = stack.pop() {
        if output.len() >= limit || visited >= MAX_WALK_ENTRIES || dirs_visited >= 2048 {
            break;
        }
        dirs_visited += 1;
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        let mut children: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            visited += 1;
            if visited >= MAX_WALK_ENTRIES {
                break;
            }
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if WALK_SKIP_DIRS
                    .iter()
                    .any(|skipped| skipped.eq_ignore_ascii_case(&name))
                {
                    continue;
                }
                children.push(path);
            } else if file_type.is_file() {
                output.push(path);
                if output.len() >= limit {
                    break;
                }
            }
        }
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
}

pub fn find_files_in_workspace(
    root: &Path,
    include: &[String],
    exclude: &[String],
    max_results: usize,
) -> Vec<PathBuf> {
    let limit = max_results.clamp(1, MAX_FIND_RESULTS);
    let include: Vec<String> = include
        .iter()
        .map(|pattern| normalize_glob_pattern(pattern))
        .filter(|pattern| !pattern.is_empty())
        .collect();
    let exclude: Vec<String> = exclude
        .iter()
        .map(|pattern| normalize_glob_pattern(pattern))
        .filter(|pattern| !pattern.is_empty())
        .collect();
    let walk_limit = if include.is_empty() {
        limit
    } else {
        (limit * 20).max(1000).min(MAX_WALK_ENTRIES)
    };
    let mut files = Vec::new();
    walk_files(root, &mut files, walk_limit);
    let mut results: Vec<PathBuf> = files
        .into_iter()
        .filter(|path| {
            let Ok(relative) = path.strip_prefix(root) else {
                return false;
            };
            let relative = relative.to_string_lossy().replace('\\', "/");
            let included = if include.is_empty() {
                true
            } else {
                glob_matches_any(&include, &relative)
            };
            included && !glob_matches_any(&exclude, &relative)
        })
        .collect();
    results.sort();
    results.truncate(limit);
    results
}

pub fn workspace_contains(root: &Path, pattern: &str) -> bool {
    !find_files_in_workspace(root, &[pattern.to_string()], &[], 1).is_empty()
}

fn storage_root(registry_root: &Path, extension_id: &str) -> PathBuf {
    registry_root.join("js_storage").join(extension_id)
}

fn read_json_object(path: &Path) -> Map<String, Value> {
    match std::fs::read(path) {
        Ok(bytes) if bytes.len() <= 4 * 1024 * 1024 => serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default(),
        _ => Map::new(),
    }
}

fn write_json_object(path: &Path, object: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    let encoded = serde_json::to_vec_pretty(&Value::Object(object.clone()))
        .map_err(|error| format!("encode memento state: {error}"))?;
    std::fs::write(path, encoded).map_err(|error| format!("write {}: {error}", path.display()))
}

fn workspace_key(workspace_root: Option<&Path>) -> String {
    workspace_root
        .map(|root| root.display().to_string())
        .unwrap_or_else(|| "<no-workspace>".to_string())
}

pub fn memento_get(
    registry_root: &Path,
    extension_id: &str,
    scope: &str,
    workspace_root: Option<&Path>,
) -> Value {
    let directory = storage_root(registry_root, extension_id);
    if scope == "global" {
        let object = read_json_object(&directory.join("global_state.json"));
        return object.get("value").cloned().unwrap_or(Value::Object(Map::new()));
    }
    let document = read_json_object(&directory.join("workspace_state.json"));
    let key = workspace_key(workspace_root);
    document
        .get(&key)
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()))
}

pub fn memento_update(
    registry_root: &Path,
    extension_id: &str,
    scope: &str,
    workspace_root: Option<&Path>,
    key: &str,
    value: Option<Value>,
) -> Result<(), String> {
    if key.is_empty() || key.chars().count() > 1024 {
        return Err("memento key must be 1-1024 characters".to_string());
    }
    let directory = storage_root(registry_root, extension_id);
    if scope == "global" {
        let path = directory.join("global_state.json");
        let mut document = read_json_object(&path);
        let mut state = document
            .remove("value")
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default();
        match value {
            Some(value) => {
                state.insert(key.to_string(), value);
            }
            None => {
                state.remove(key);
            }
        }
        document.insert("value".to_string(), Value::Object(state));
        return write_json_object(&path, &document);
    }
    let path = directory.join("workspace_state.json");
    let mut document = read_json_object(&path);
    let root_key = workspace_key(workspace_root);
    let mut state = document
        .get(&root_key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    match value {
        Some(value) => {
            state.insert(key.to_string(), value);
        }
        None => {
            state.remove(key);
        }
    }
    document.insert(root_key, Value::Object(state));
    write_json_object(&path, &document)
}

pub fn memento_keys(
    registry_root: &Path,
    extension_id: &str,
    scope: &str,
    workspace_root: Option<&Path>,
) -> Vec<String> {
    memento_get(registry_root, extension_id, scope, workspace_root)
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default()
}

#[cfg(windows)]
mod windows_secrets {
    use std::ptr;

    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target_name(extension_id: &str, key: &str) -> Vec<u16> {
        wide(&format!("Nova.ExtensionSecret.{extension_id}.{key}"))
    }

    pub fn get(extension_id: &str, key: &str) -> Result<Option<String>, String> {
        let target = target_name(extension_id, key);
        let mut credential: *mut CREDENTIALW = ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            if error == ERROR_NOT_FOUND {
                return Ok(None);
            }
            return Err(format!("Windows Credential Manager read failed ({error})"));
        }
        if credential.is_null() {
            return Ok(None);
        }
        let value = unsafe {
            let credential = &*credential;
            let bytes = if credential.CredentialBlobSize == 0
                || credential.CredentialBlob.is_null()
            {
                Vec::new()
            } else {
                std::slice::from_raw_parts(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .to_vec()
            };
            CredFree(credential as *const CREDENTIALW as *const _);
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(Some(value))
    }

    pub fn store(extension_id: &str, key: &str, value: &str) -> Result<(), String> {
        let target = wide(&format!("Nova.ExtensionSecret.{extension_id}.{key}"));
        let mut blob = value.as_bytes().to_vec();
        let credential = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_ptr() as *mut u16,
            Comment: ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len().min(u32::MAX as usize) as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: ptr::null_mut(),
            TargetAlias: ptr::null_mut(),
            UserName: ptr::null_mut(),
        };
        let ok = unsafe { CredWriteW(&credential, 0) };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            return Err(format!("Windows Credential Manager write failed ({error})"));
        }
        Ok(())
    }

    pub fn delete(extension_id: &str, key: &str) -> Result<(), String> {
        let target = target_name(extension_id, key);
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            if error == ERROR_NOT_FOUND {
                return Ok(());
            }
            return Err(format!("Windows Credential Manager delete failed ({error})"));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod windows_secrets {
    pub fn get(_extension_id: &str, _key: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    pub fn store(_extension_id: &str, _key: &str, _value: &str) -> Result<(), String> {
        Err("Windows Credential Manager is only available on Windows".to_string())
    }
    pub fn delete(_extension_id: &str, _key: &str) -> Result<(), String> {
        Ok(())
    }
}

fn validate_secret_key(key: &str) -> Result<(), String> {
    if key.trim().is_empty() || key.chars().count() > 512 {
        return Err("secret key must be 1-512 characters".to_string());
    }
    Ok(())
}

pub fn secret_get(extension_id: &str, key: &str) -> Result<Option<String>, String> {
    validate_secret_key(key)?;
    windows_secrets::get(extension_id, key)
}

pub fn secret_store(extension_id: &str, key: &str, value: &str) -> Result<(), String> {
    validate_secret_key(key)?;
    if value.len() > 512 * 1024 {
        return Err("secret value is larger than 512 KiB".to_string());
    }
    windows_secrets::store(extension_id, key, value)
}

pub fn secret_delete(extension_id: &str, key: &str) -> Result<(), String> {
    validate_secret_key(key)?;
    windows_secrets::delete(extension_id, key)
}

pub fn secrets_summary_value() -> Value {
    json!({ "backend": "windows-credential-manager" })
}

#[cfg(windows)]
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn clipboard_read_text() -> Result<String, String> {
    use std::ptr;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return Ok(String::new());
        }
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err(format!("could not open clipboard ({})", GetLastError()));
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            CloseClipboard();
            return Ok(String::new());
        }
        let pointer = GlobalLock(handle);
        if pointer.is_null() {
            CloseClipboard();
            return Err("could not lock clipboard text".to_string());
        }
        let units = GlobalSize(handle) / 2;
        let slice = std::slice::from_raw_parts(pointer as *const u16, units);
        let length = slice.iter().position(|unit| *unit == 0).unwrap_or(slice.len());
        let text = String::from_utf16_lossy(&slice[..length]);
        GlobalUnlock(handle);
        CloseClipboard();
        Ok(text)
    }
}

#[cfg(windows)]
pub fn clipboard_write_text(text: &str) -> Result<(), String> {
    use std::ptr;
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    const CF_UNICODETEXT: u32 = 13;
    let encoded: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err(format!("could not open clipboard ({})", GetLastError()));
        }
        if EmptyClipboard() == 0 {
            let error = GetLastError();
            CloseClipboard();
            return Err(format!("could not clear clipboard ({error})"));
        }
        let handle = GlobalAlloc(GMEM_MOVEABLE, encoded.len() * 2);
        if handle.is_null() {
            CloseClipboard();
            return Err("could not allocate clipboard memory".to_string());
        }
        let pointer = GlobalLock(handle);
        if pointer.is_null() {
            CloseClipboard();
            return Err("could not lock clipboard memory".to_string());
        }
        std::ptr::copy_nonoverlapping(encoded.as_ptr(), pointer as *mut u16, encoded.len());
        GlobalUnlock(handle);
        if SetClipboardData(CF_UNICODETEXT, handle).is_null() {
            let error = GetLastError();
            CloseClipboard();
            return Err(format!("could not set clipboard text ({error})"));
        }
        CloseClipboard();
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn clipboard_read_text() -> Result<String, String> {
    Ok(String::new())
}

#[cfg(not(windows))]
pub fn clipboard_write_text(_text: &str) -> Result<(), String> {
    Err("Clipboard access is only available on Windows".to_string())
}

pub fn diagnostics_from_js(path: &Path, entries: &[Value]) -> Vec<Value> {
    entries
        .iter()
        .filter(|entry| entry.is_object())
        .filter_map(|entry| {
            let range = entry.get("range")?;
            let start = range.get("start")?;
            let end = range.get("end")?;
            let line = start.get("line")?.as_u64().unwrap_or(0);
            let character = start.get("character")?.as_u64().unwrap_or(0);
            let end_line = end.get("line")?.as_u64().unwrap_or(line);
            let end_character = end.get("character")?.as_u64().unwrap_or(character);
            let severity = entry.get("severity").and_then(Value::as_u64).unwrap_or(1);
            let message = entry
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            let mut raw = Map::new();
            if let Some(source) = entry.get("source").and_then(Value::as_str) {
                raw.insert("source".to_string(), Value::String(source.to_string()));
            }
            if let Some(code) = entry.get("code")
                && !code.is_null()
            {
                raw.insert("code".to_string(), code.clone());
            }
            if let Some(tags) = entry.get("tags").and_then(Value::as_array) {
                raw.insert("tags".to_string(), Value::Array(tags.clone()));
            }
            if let Some(related) = entry.get("relatedInformation").and_then(Value::as_array) {
                let related: Vec<Value> = related
                    .iter()
                    .filter_map(|item| {
                        let location = item.get("location");
                        let message = item.get("message")?.as_str()?;
                        let uri = location
                            .and_then(|location| location.get("uri"))
                            .or_else(|| item.get("uri"))
                            .or_else(|| item.get("path"))
                            .and_then(Value::as_str)?;
                        let range = location
                            .and_then(|location| location.get("range"))
                            .or_else(|| item.get("range"))?;
                        let uri = if uri.contains("://") {
                            uri.to_string()
                        } else {
                            crate::lsp::path_to_uri(Path::new(uri))
                        };
                        Some(json!({
                            "location": { "uri": uri, "range": range },
                            "message": message,
                        }))
                    })
                    .collect();
                raw.insert("relatedInformation".to_string(), Value::Array(related));
            }
            Some(json!({
                "path": path.display().to_string(),
                "line": line,
                "endLine": end_line,
                "start": character,
                "end": end_character,
                "severity": severity,
                "message": message,
                "raw": Value::Object(raw),
            }))
        })
        .collect()
}

pub fn parse_js_diagnostics(path: &Path, entries: &[Value]) -> Vec<(PathBuf, crate::lsp::Diagnostic)> {
    diagnostics_from_js(path, entries)
        .into_iter()
        .filter_map(|value| {
            let js_severity = value.get("severity")?.as_u64()?;
            // The editor API uses 0..3 (Error, Warning, Information, Hint); LSP uses 1..4.
            let severity = match js_severity {
                0 => 1,
                1 => 2,
                2 => 3,
                3 => 4,
                other => other.clamp(1, 4) as u32,
            };
            let diagnostic = crate::lsp::Diagnostic {
                line: value.get("line")?.as_u64()? as u32,
                end_line: value.get("endLine")?.as_u64()? as u32,
                start: value.get("start")?.as_u64()? as u32,
                end: value.get("end")?.as_u64()? as u32,
                severity,
                message: value.get("message")?.as_str()?.to_string(),
                raw: value.get("raw").cloned().unwrap_or(Value::Null),
            };
            Some((path.to_path_buf(), diagnostic))
        })
        .collect()
}

pub fn json_to_string_map(value: Option<&Value>) -> BTreeMap<String, Value> {
    value
        .and_then(Value::as_object)
        .map(|object| object.iter().map(|(key, value)| (key.clone(), value.clone())).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matching_handles_common_patterns() {
        assert!(glob_matches("**/*.md", "docs/readme.md"));
        assert!(glob_matches("**/*.md", "readme.md"));
        assert!(glob_matches("src/*.rs", "src/lib.rs"));
        assert!(!glob_matches("src/*.rs", "src/nested/lib.rs"));
        assert!(glob_matches("**/*.{rs,toml}", "Cargo.toml"));
        assert!(glob_matches("*.md", "docs/guide.md"));
        assert!(!glob_matches("**/node_modules/**", "src/lib.rs"));
        assert!(glob_matches("**/node_modules/**", "node_modules/pkg/index.js"));
    }

    #[test]
    fn find_files_walks_and_filters() {
        let root = std::env::temp_dir().join(format!("nova_js_support_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(root.join("README.md"), "# demo").unwrap();
        std::fs::write(root.join("node_modules/pkg/index.js"), "x").unwrap();
        let found = find_files_in_workspace(&root, &["**/*.rs".to_string()], &[], 10);
        assert_eq!(found, vec![root.join("src/main.rs")]);
        let markdown = find_files_in_workspace(&root, &["**/*.md".to_string()], &[], 10);
        assert_eq!(markdown, vec![root.join("README.md")]);
        let all = find_files_in_workspace(&root, &[], &[], 10);
        assert_eq!(all.len(), 2);
        assert!(workspace_contains(&root, "**/main.rs"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn mementos_persist_per_workspace_and_global() {
        let root = std::env::temp_dir().join(format!(
            "nova_js_memento_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let workspace_a = root.join("a");
        let workspace_b = root.join("b");
        memento_update(&root, "acme.demo", "workspace", Some(&workspace_a), "count", Some(json!(3))).unwrap();
        assert_eq!(
            memento_get(&root, "acme.demo", "workspace", Some(&workspace_a))["count"],
            json!(3)
        );
        assert_eq!(
            memento_get(&root, "acme.demo", "workspace", Some(&workspace_b)),
            json!({})
        );
        memento_update(&root, "acme.demo", "global", None, "theme", Some(json!("dark"))).unwrap();
        assert_eq!(memento_get(&root, "acme.demo", "global", None)["theme"], json!("dark"));
        assert_eq!(memento_keys(&root, "acme.demo", "global", None), vec!["theme".to_string()]);
        memento_update(&root, "acme.demo", "global", None, "theme", None).unwrap();
        assert_eq!(memento_get(&root, "acme.demo", "global", None), json!({}));
        let _ = std::fs::remove_dir_all(&root);
    }
}
