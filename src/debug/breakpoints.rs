use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceBreakpoint {
    pub path: PathBuf,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_message: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(skip)]
    pub verified: bool,
    #[serde(skip)]
    pub adapter_message: Option<String>,
}

fn default_true() -> bool {
    true
}

impl SourceBreakpoint {
    pub fn new(path: impl Into<PathBuf>, line: usize) -> Self {
        Self {
            path: path.into(),
            line,
            condition: None,
            hit_condition: None,
            log_message: None,
            enabled: true,
            verified: false,
            adapter_message: None,
        }
    }

    pub fn is_logpoint(&self) -> bool {
        self.log_message.as_deref().is_some_and(|text| !text.trim().is_empty())
    }

    pub fn is_conditional(&self) -> bool {
        self.condition.as_deref().is_some_and(|text| !text.trim().is_empty())
    }

    pub fn is_hit_count(&self) -> bool {
        self.hit_condition.as_deref().is_some_and(|text| !text.trim().is_empty())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FunctionBreakpoint {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_condition: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(skip)]
    pub verified: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakpointState {
    #[serde(default)]
    pub source: Vec<SourceBreakpoint>,
    #[serde(default)]
    pub function: Vec<FunctionBreakpoint>,
    #[serde(default)]
    pub exception_filters: Vec<String>,
}

impl BreakpointState {
    pub fn contains(&self, path: &Path, line: usize) -> bool {
        self.source
            .iter()
            .any(|breakpoint| same_path(&breakpoint.path, path) && breakpoint.line == line)
    }

    pub fn toggle(&mut self, path: &Path, line: usize) -> bool {
        if let Some(index) = self
            .source
            .iter()
            .position(|breakpoint| same_path(&breakpoint.path, path) && breakpoint.line == line)
        {
            self.source.remove(index);
            false
        } else {
            self.source.push(SourceBreakpoint::new(path.to_path_buf(), line.max(1)));
            true
        }
    }

    pub fn set_source(&mut self, original: &SourceBreakpoint, updated: SourceBreakpoint) {
        if let Some(index) = self
            .source
            .iter()
            .position(|breakpoint| same_path(&breakpoint.path, &original.path) && breakpoint.line == original.line)
        {
            let mut updated = updated;
            updated.path = original.path.clone();
            self.source[index] = updated;
        } else {
            self.source.push(updated);
        }
    }

    pub fn remove(&mut self, path: &Path, line: usize) -> bool {
        let before = self.source.len();
        self.source
            .retain(|breakpoint| !(same_path(&breakpoint.path, path) && breakpoint.line == line));
        self.source.len() != before
    }

    pub fn breakpoints_for(&self, path: &Path) -> Vec<&SourceBreakpoint> {
        let mut breakpoints: Vec<&SourceBreakpoint> = self
            .source
            .iter()
            .filter(|breakpoint| breakpoint.enabled && same_path(&breakpoint.path, path))
            .collect();
        breakpoints.sort_by_key(|breakpoint| breakpoint.line);
        breakpoints
    }

    pub fn enabled_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for breakpoint in &self.source {
            if breakpoint.enabled
                && !paths
                    .iter()
                    .any(|path: &PathBuf| same_path(path, &breakpoint.path))
            {
                paths.push(breakpoint.path.clone());
            }
        }
        paths.sort_by_key(|path| normalized_key(path));
        paths
    }

    pub fn dap_source_breakpoints(&self, path: &Path) -> Value {
        let breakpoints: Vec<Value> = self
            .breakpoints_for(path)
            .into_iter()
            .map(|breakpoint| {
                let mut value = json!({ "line": breakpoint.line });
                if let Some(condition) = breakpoint.condition.as_deref().filter(|text| !text.trim().is_empty()) {
                    value["condition"] = json!(condition.trim());
                }
                if let Some(hit) = breakpoint.hit_condition.as_deref().filter(|text| !text.trim().is_empty()) {
                    value["hitCondition"] = json!(hit.trim());
                }
                if let Some(log) = breakpoint.log_message.as_deref().filter(|text| !text.trim().is_empty()) {
                    value["logMessage"] = json!(log);
                }
                value
            })
            .collect();
        json!({
            "source": { "path": path.to_string_lossy() },
            "breakpoints": breakpoints,
            "lines": breakpoints_lines(&self.breakpoints_for(path)),
            "sourceModified": false,
        })
    }

    pub fn dap_function_breakpoints(&self) -> Value {
        let breakpoints: Vec<Value> = self
            .function
            .iter()
            .filter(|breakpoint| breakpoint.enabled)
            .map(|breakpoint| {
                let mut value = json!({ "name": breakpoint.name });
                if let Some(condition) = breakpoint.condition.as_deref().filter(|text| !text.trim().is_empty()) {
                    value["condition"] = json!(condition.trim());
                }
                if let Some(hit) = breakpoint.hit_condition.as_deref().filter(|text| !text.trim().is_empty()) {
                    value["hitCondition"] = json!(hit.trim());
                }
                value
            })
            .collect();
        json!({ "breakpoints": breakpoints })
    }

    pub fn dap_exception_breakpoints(&self) -> Value {
        let filters: Vec<&String> = self.exception_filters.iter().filter(|filter| !filter.is_empty()).collect();
        json!({ "filters": filters })
    }

    pub fn add_function(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.function.iter().any(|breakpoint| breakpoint.name == name) {
            return false;
        }
        self.function.push(FunctionBreakpoint {
            name: name.to_string(),
            enabled: true,
            ..Default::default()
        });
        true
    }

    pub fn remove_function(&mut self, name: &str) -> bool {
        let before = self.function.len();
        self.function.retain(|breakpoint| breakpoint.name != name);
        self.function.len() != before
    }

    pub fn toggle_exception_filter(&mut self, filter: &str, enabled: bool) {
        self.exception_filters.retain(|existing| existing != filter);
        if enabled {
            self.exception_filters.push(filter.to_string());
        }
    }

    pub fn reset_verification(&mut self) {
        for breakpoint in &mut self.source {
            breakpoint.verified = false;
            breakpoint.adapter_message = None;
        }
        for breakpoint in &mut self.function {
            breakpoint.verified = false;
        }
    }

    pub fn apply_breakpoint_event(&mut self, body: &Value) {
        let reason = body.get("reason").and_then(Value::as_str).unwrap_or_default();
        let Some(breakpoint) = body.get("breakpoint") else {
            return;
        };
        let Some(path) = breakpoint
            .get("source")
            .and_then(|source| source.get("path"))
            .and_then(Value::as_str)
            .map(PathBuf::from)
        else {
            return;
        };
        let line = breakpoint.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
        let verified = breakpoint
            .get("verified")
            .and_then(Value::as_bool)
            .unwrap_or(reason == "changed");
        let message = breakpoint.get("message").and_then(Value::as_str).map(str::to_string);
        if let Some(entry) = self
            .source
            .iter_mut()
            .find(|entry| same_path(&entry.path, &path) && entry.line == line)
        {
            entry.verified = verified;
            entry.adapter_message = message;
        }
    }

    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<BreakpointState>(&text).ok())
            .map(|mut state| {
                state.reset_verification();
                state
            })
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, text).map_err(|error| error.to_string())?;
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&temp, path).or_else(|_| {
            let _ = fs::remove_file(&temp);
            Err(String::from("Failed to save breakpoints"))
        })
    }
}

fn breakpoints_lines(breakpoints: &[&SourceBreakpoint]) -> Vec<usize> {
    breakpoints.iter().map(|breakpoint| breakpoint.line).collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathMapping {
    pub local_root: PathBuf,
    pub remote_root: PathBuf,
}

impl PathMapping {
    pub fn map_local_path(&self, path: &Path) -> Option<PathBuf> {
        map_prefix(path, &self.local_root, &self.remote_root)
    }

    pub fn map_remote_path(&self, path: &Path) -> Option<PathBuf> {
        map_prefix(path, &self.remote_root, &self.local_root)
    }
}

pub fn map_local_path(mappings: &[PathMapping], path: &Path) -> PathBuf {
    for mapping in mappings {
        if let Some(mapped) = mapping.map_local_path(path) {
            return mapped;
        }
    }
    path.to_path_buf()
}

pub fn map_remote_path(mappings: &[PathMapping], path: &Path) -> Option<PathBuf> {
    for mapping in mappings {
        if let Some(mapped) = mapping.map_remote_path(path) {
            return Some(mapped);
        }
    }
    None
}

fn map_prefix(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let path_text = normalized_key(path);
    let from_text = normalized_key(from);
    if from_text.is_empty() {
        return None;
    }
    let from_trimmed = from_text.trim_end_matches(['\\', '/']);
    if path_text == from_trimmed {
        return Some(to.to_path_buf());
    }
    let prefix = if from_trimmed.ends_with('\\') || from_trimmed.ends_with('/') {
        from_trimmed.to_string()
    } else {
        format!("{from_trimmed}\\")
    };
    if !path_text.starts_with(&prefix) {
        return None;
    }
    let raw = path.to_string_lossy().to_string();
    let raw = raw.strip_prefix("\\\\?\\").unwrap_or(&raw);
    let remainder = raw.get(prefix.len()..)?;
    Some(to.join(remainder))
}

pub fn normalized_key(path: &Path) -> String {
    let mut text = path.to_string_lossy().replace('/', "\\");
    if let Some(stripped) = text.strip_prefix("\\\\?\\") {
        text = stripped.to_string();
    }
    while text.len() > 3 && text.ends_with('\\') {
        text.pop();
    }
    text.to_lowercase()
}

pub fn same_path(left: &Path, right: &Path) -> bool {
    normalized_key(left) == normalized_key(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nova-debug-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn breakpoint_payloads_carry_conditions_hit_counts_and_logpoints() {
        let mut state = BreakpointState::default();
        let path = PathBuf::from(r"C:\work\main.rs");
        state.toggle(&path, 12);
        state.source[0].condition = Some("x > 1".into());
        state.source[0].hit_condition = Some(">= 3".into());
        state.source[0].log_message = Some("x={x}".into());
        state.source.push(SourceBreakpoint::new(&path, 20));
        state.source[1].enabled = false;
        state.add_function("main");
        state.toggle_exception_filter("uncaught", true);

        let payload = state.dap_source_breakpoints(&path);
        let breakpoints = payload["breakpoints"].as_array().unwrap();
        assert_eq!(breakpoints.len(), 1);
        assert_eq!(breakpoints[0]["line"], 12);
        assert_eq!(breakpoints[0]["condition"], "x > 1");
        assert_eq!(breakpoints[0]["hitCondition"], ">= 3");
        assert_eq!(breakpoints[0]["logMessage"], "x={x}");
        assert_eq!(state.dap_function_breakpoints()["breakpoints"][0]["name"], "main");
        assert_eq!(state.dap_exception_breakpoints()["filters"][0], "uncaught");
        assert!(state.source[0].is_logpoint());
    }

    #[test]
    fn breakpoints_persist_and_verification_events_update_state() {
        let dir = temp_dir("bp-persist");
        let file = dir.join(".nova").join("breakpoints.json");
        let path = dir.join("src").join("lib.rs");
        let mut state = BreakpointState::default();
        assert!(state.toggle(&path, 7));
        state.source[0].verified = true;
        state.add_function("work");
        state.toggle_exception_filter("all", true);
        state.save(&file).unwrap();

        let mut loaded = BreakpointState::load(&file);
        assert_eq!(loaded.source.len(), 1);
        assert_eq!(loaded.source[0].line, 7);
        assert!(!loaded.source[0].verified);
        assert_eq!(loaded.function[0].name, "work");
        assert_eq!(loaded.exception_filters, vec!["all".to_string()]);

        loaded.apply_breakpoint_event(&json!({
            "reason": "changed",
            "breakpoint": {"verified": true, "line": 7, "source": {"path": path.to_string_lossy()}}
        }));
        assert!(loaded.source[0].verified);
        assert!(!loaded.toggle(&path, 7));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn path_mappings_translate_both_directions_and_drive_remote_stack_paths() {
        let mapping = PathMapping {
            local_root: PathBuf::from(r"C:\src\app"),
            remote_root: PathBuf::from("/workspace"),
        };
        assert_eq!(
            mapping.map_local_path(Path::new(r"c:\SRC\app\src\main.rs")),
            Some(PathBuf::from("/workspace/src/main.rs"))
        );
        assert_eq!(
            mapping.map_remote_path(Path::new("/workspace/src/main.rs")),
            Some(PathBuf::from(r"C:\src\app/src/main.rs"))
        );
        assert_eq!(map_local_path(&[mapping.clone()], Path::new("/other")), PathBuf::from("/other"));
        assert_eq!(
            map_remote_path(&[mapping], Path::new("/workspace/lib.rs")),
            Some(PathBuf::from(r"C:\src\app/lib.rs"))
        );
    }
}
