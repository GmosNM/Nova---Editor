use super::python::{PythonEnvironment, clean_path, path_key, resolve_python_environment};
use crate::settings::{EditorConfig, TypeCheckingMode};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LspConfiguration {
    pub python_environment: Option<PythonEnvironment>,
    pub type_checking_mode: TypeCheckingMode,
    pub extra_paths: Vec<PathBuf>,
    pub server_settings: BTreeMap<String, Value>,
    pub preferred_servers: BTreeMap<String, String>,
}

impl LspConfiguration {
    pub fn preferred_server(&self, language: &str) -> Option<&str> {
        self.preferred_servers.get(language).map(String::as_str)
    }
}

pub fn resolve_lsp_configuration(
    workspace_root: Option<&Path>,
    file: Option<&Path>,
    language: Option<&str>,
    config: &EditorConfig,
) -> LspConfiguration {
    let python_environment = file
        .filter(|_| language.is_some_and(|language| language.eq_ignore_ascii_case("python")))
        .and_then(|path| {
            resolve_python_environment(workspace_root, Some(path), &config.python.interpreter)
        });
    let server_settings = parse_server_settings(&config.lsp.server_settings);
    let preferred_servers = parse_preferred_servers(&server_settings);
    LspConfiguration {
        python_environment,
        type_checking_mode: config.lsp.type_checking_mode,
        extra_paths: parse_extra_paths(workspace_root, &config.lsp.extra_paths),
        server_settings,
        preferred_servers,
    }
}

fn parse_preferred_servers(settings: &BTreeMap<String, Value>) -> BTreeMap<String, String> {
    let source = settings
        .get("preferredServers")
        .or_else(|| {
            settings
                .get("nova")
                .and_then(|nova| nova.get("preferredServers"))
        });
    let mut preferred = BTreeMap::new();
    if let Some(entries) = source.and_then(Value::as_object) {
        for (language, server) in entries {
            if let Some(server) = server.as_str()
                && !server.trim().is_empty()
            {
                preferred.insert(language.to_ascii_lowercase(), server.trim().to_owned());
            }
        }
    }
    preferred
}

fn parse_extra_paths(workspace_root: Option<&Path>, text: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let trimmed = trimmed.trim_matches(|character| character == '"' || character == '\'');
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        let path = if path.is_absolute() {
            path
        } else if let Some(root) = workspace_root {
            root.join(path)
        } else {
            path
        };
        let path = clean_path(&path);
        if seen.insert(path_key(&path)) {
            paths.push(path);
        }
    }
    paths
}

fn parse_server_settings(text: &str) -> BTreeMap<String, Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return BTreeMap::new();
    }
    serde_json::from_str(trimmed).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_paths_resolve_relative_entries_and_ignore_comments_and_duplicates() {
        let workspace = Path::new(r"C:\workspace");
        let paths = parse_extra_paths(
            Some(workspace),
            "libs\n# comment\n\n\"external/stubs\"\nC:\\shared\\stubs\nlibs\n",
        );
        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"C:\workspace\libs"),
                PathBuf::from(r"C:\workspace\external\stubs"),
                PathBuf::from(r"C:\shared\stubs"),
            ]
        );
    }

    #[test]
    fn resolved_configuration_includes_general_language_server_settings() {
        let mut config = EditorConfig::default();
        config.lsp.type_checking_mode = TypeCheckingMode::Strict;
        config.lsp.extra_paths = "libs".to_owned();
        config.lsp.server_settings = r#"{"rust-analyzer":{"checkOnSave":false}}"#.to_owned();

        let configuration =
            resolve_lsp_configuration(Some(Path::new(r"C:\workspace")), None, None, &config);
        assert_eq!(configuration.type_checking_mode, TypeCheckingMode::Strict);
        assert_eq!(
            configuration.extra_paths,
            vec![PathBuf::from(r"C:\workspace\libs")]
        );
        assert_eq!(
            configuration.server_settings["rust-analyzer"]["checkOnSave"],
            Value::Bool(false)
        );
        assert!(configuration.python_environment.is_none());
    }
}
