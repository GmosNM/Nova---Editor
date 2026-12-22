use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::breakpoints::PathMapping;
use crate::terminal::resolve_program_in;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DebugRequestKind {
    #[default]
    Launch,
    Attach,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchConfiguration {
    pub name: String,
    #[serde(default)]
    pub adapter: String,
    #[serde(default)]
    pub request: DebugRequestKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub stop_on_entry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub console: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_launch_task: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_maps: Vec<PathMapping>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_pid: Option<u32>,
    #[serde(default)]
    pub privileged: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adapter_args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub framework: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl LaunchConfiguration {
    pub fn requires_safety_confirmation(&self) -> bool {
        self.request == DebugRequestKind::Attach || self.privileged
    }

    pub fn request_name(&self) -> &'static str {
        match self.request {
            DebugRequestKind::Launch => "launch",
            DebugRequestKind::Attach => "attach",
        }
    }

    pub fn adapter_id(&self) -> &str {
        if self.adapter.trim().is_empty() {
            "lldb-dap"
        } else {
            self.adapter.trim()
        }
    }

    #[cfg(test)]
    pub fn launch_arguments(&self, root: Option<&Path>) -> Value {
        self.launch_arguments_with_file(root, None)
    }

    pub fn launch_arguments_with_file(&self, root: Option<&Path>, file: Option<&Path>) -> Value {
        let env_lookup = |name: &str| std::env::var(name).ok();
        let expand = |text: &str| expand_variables_with_file(text, root, file, &env_lookup);
        let mut arguments = Map::new();
        for (key, value) in &self.extra {
            arguments.insert(key.clone(), value.clone());
        }
        match self.request {
            DebugRequestKind::Launch => {
                arguments.insert("request".into(), json!("launch"));
                if let Some(program) = self.program.as_deref().filter(|text| !text.trim().is_empty()) {
                    arguments.insert("program".into(), json!(expand(program)));
                }
                if let Some(module) = self.module.as_deref().filter(|text| !text.trim().is_empty()) {
                    arguments.insert("module".into(), json!(expand(module)));
                }
                arguments.insert(
                    "args".into(),
                    json!(self.args.iter().map(|arg| expand(arg)).collect::<Vec<_>>()),
                );
                let cwd = self
                    .cwd
                    .as_deref()
                    .filter(|text| !text.trim().is_empty())
                    .map(expand)
                    .or_else(|| root.map(|root| root.to_string_lossy().to_string()));
                if let Some(cwd) = cwd {
                    arguments.insert("cwd".into(), json!(cwd));
                }
                if !self.env.is_empty() {
                    let env: Map<String, Value> = self
                        .env
                        .iter()
                        .map(|(key, value)| (key.clone(), json!(expand(value))))
                        .collect();
                    arguments.insert("env".into(), Value::Object(env));
                }
                arguments.insert("stopOnEntry".into(), json!(self.stop_on_entry));
                if let Some(console) = self.console.as_deref().filter(|text| !text.trim().is_empty()) {
                    arguments.insert("console".into(), json!(console));
                }
            }
            DebugRequestKind::Attach => {
                arguments.insert("request".into(), json!("attach"));
                if let Some(pid) = self.attach_pid {
                    arguments.insert("processId".into(), json!(pid));
                }
                if let Some(program) = self.program.as_deref().filter(|text| !text.trim().is_empty()) {
                    arguments.insert("program".into(), json!(expand(program)));
                }
                if let Some(module) = self.module.as_deref().filter(|text| !text.trim().is_empty()) {
                    arguments.insert("module".into(), json!(expand(module)));
                }
                if let Some(port) = self.extra.get("port").cloned().or_else(|| self.extra.get("attachPort").cloned()) {
                    arguments.insert("port".into(), port);
                }
                if let Some(cwd) = self.cwd.as_deref().filter(|text| !text.trim().is_empty()) {
                    arguments.insert("cwd".into(), json!(expand(cwd)));
                }
            }
        }
        Value::Object(arguments)
    }
}

pub fn expand_variables_with_file(
    text: &str,
    root: Option<&Path>,
    file: Option<&Path>,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> String {
    let root_text = root
        .map(|root| root.to_string_lossy().to_string())
        .unwrap_or_default();
    let file_text = file
        .map(|file| file.to_string_lossy().to_string())
        .unwrap_or_default();
    let dirname_text = file
        .and_then(Path::parent)
        .map(|parent| parent.to_string_lossy().to_string())
        .unwrap_or_default();
    let basename_text = file
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let stem_text = file
        .and_then(Path::file_stem)
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let extension_text = file
        .and_then(Path::extension)
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    let dirname_basename = file
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let root_basename = root
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut result = text
        .replace("${workspaceFolderBasename}", &root_basename)
        .replace("${workspaceFolder}", &root_text)
        .replace("${workspaceRoot}", &root_text)
        .replace("${fileDirnameBasename}", &dirname_basename)
        .replace("${fileDirname}", &dirname_text)
        .replace("${fileBasenameNoExtension}", &stem_text)
        .replace("${fileBasename}", &basename_text)
        .replace("${fileExtname}", &extension_text)
        .replace("${file}", &file_text);
    while let Some(start) = result.find("${env:") {
        let Some(relative_end) = result[start + 6..].find('}') else {
            break;
        };
        let end = start + 6 + relative_end;
        let name = &result[start + 6..end];
        let value = env_lookup(name).unwrap_or_default();
        result.replace_range(start..=end, &value);
    }
    let mut output = String::with_capacity(result.len());
    let bytes = result.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if let Some(relative_end) = result[index + 1..].find('%') {
                let end = index + 1 + relative_end;
                let name = &result[index + 1..end];
                if !name.is_empty() && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
                    if let Some(value) = env_lookup(name) {
                        output.push_str(&value);
                        index = end + 1;
                        continue;
                    }
                }
            }
        }
        let ch = result[index..].chars().next().unwrap();
        output.push(ch);
        index += ch.len_utf8();
    }
    output
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub commands: &'static [(&'static str, &'static [&'static str])],
    pub install_hint: &'static str,
    pub managed_install: Option<&'static str>,
}

pub const ADAPTER_SPECS: &[AdapterSpec] = &[
    AdapterSpec {
        id: "lldb-dap",
        label: "LLDB DAP",
        commands: &[("lldb-dap", &[])],
        install_hint: "Install LLVM and make sure lldb-dap is on PATH, or set the adapter to a full path.",
        managed_install: Some("Install LLVM (includes lldb-dap)"),
    },
    AdapterSpec {
        id: "debugpy",
        label: "Python debugpy",
        commands: &[("python", &["-m", "debugpy.adapter"]), ("py", &["-m", "debugpy.adapter"])],
        install_hint: "Install Python and run: pip install debugpy",
        managed_install: Some("Install debugpy with pip"),
    },
    AdapterSpec {
        id: "js-debug",
        label: "JavaScript debug adapter",
        commands: &[("js-debug-dap", &[]), ("node", &[])],
        install_hint: "Install a DAP-compatible JavaScript adapter (for example js-debug-dap) or set the adapter path.",
        managed_install: Some("Install js-debug-dap with npm"),
    },
    AdapterSpec {
        id: "dlv",
        label: "Go Delve",
        commands: &[("dlv", &["dap"])],
        install_hint: "Install Delve: go install github.com/go-delve/delve/cmd/dlv@latest",
        managed_install: Some("Install Delve with go install"),
    },
    AdapterSpec {
        id: "gdb",
        label: "GNU GDB",
        commands: &[("gdb", &["--interpreter=dap"])],
        install_hint: "Install GDB with DAP support and add it to PATH.",
        managed_install: None,
    },
    AdapterSpec {
        id: "netcoredbg",
        label: ".NET Core debugger",
        commands: &[("netcoredbg", &["--interpreter=vscode"])],
        install_hint: "Install netcoredbg and add it to PATH.",
        managed_install: Some("Download netcoredbg"),
    },
];

pub fn adapter_spec(id: &str) -> Option<&'static AdapterSpec> {
    ADAPTER_SPECS.iter().find(|spec| spec.id.eq_ignore_ascii_case(id.trim()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterDiscovery {
    pub adapter_id: String,
    pub label: String,
    pub program: Option<PathBuf>,
    pub args: Vec<String>,
    pub searched: Vec<String>,
    pub install_hint: Option<String>,
    pub managed_install: Option<String>,
    pub error: Option<String>,
    pub env: BTreeMap<String, String>,
    pub server: Option<(String, u16)>,
    pub named_pipe: Option<String>,
    pub inline: Option<String>,
}

impl AdapterDiscovery {
    pub fn is_available(&self) -> bool {
        self.program.is_some() || self.server.is_some() || self.named_pipe.is_some() || self.inline.is_some()
    }

}

pub fn discover_adapter(
    adapter: &str,
    adapter_args: &[String],
    path_env: &str,
    pathext: &str,
    cwd: Option<&Path>,
) -> AdapterDiscovery {
    let requested = if adapter.trim().is_empty() { "lldb-dap" } else { adapter.trim() };
    if let Some(spec) = adapter_spec(requested) {
        let mut found = None;
        let mut searched = Vec::new();
        for (program, args) in spec.commands {
            if !searched.contains(&program.to_string()) {
                searched.push(program.to_string());
            }
            if let Some(resolved) = resolve_program_in(program, path_env, pathext, cwd) {
                found = Some((resolved, args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>()));
                break;
            }
        }
        let mut discovery = AdapterDiscovery {
            adapter_id: spec.id.to_string(),
            label: spec.label.to_string(),
            searched,
            install_hint: Some(spec.install_hint.to_string()),
            managed_install: spec.managed_install.map(str::to_string),
            ..Default::default()
        };
        if let Some((program, mut args)) = found {
            args.extend(adapter_args.iter().cloned());
            discovery.program = Some(program);
            discovery.args = args;
        } else {
            discovery.error = Some(format!(
                "{} not found on PATH. {}",
                spec.id, spec.install_hint
            ));
        }
        discovery
    } else {
        let spec_label = adapter_label_for_program(requested);
        let mut discovery = AdapterDiscovery {
            adapter_id: requested.to_string(),
            label: spec_label.to_string(),
            searched: vec![requested.to_string()],
            install_hint: Some("Set the adapter to an installed DAP adapter executable or a known adapter id.".into()),
            ..Default::default()
        };
        if let Some(program) = resolve_program_in(requested, path_env, pathext, cwd) {
            discovery.program = Some(program);
            discovery.args = adapter_args.to_vec();
        } else {
            discovery.error = Some(format!("Adapter executable '{requested}' was not found."));
        }
        discovery
    }
}

fn adapter_label_for_program(adapter: &str) -> String {
    Path::new(adapter)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Custom DAP adapter".into())
}

pub fn discover_extension_adapter(
    extension_id: &str,
    contribution: &crate::extensions::manifest::DebugAdapterContribution,
    adapter_args: &[String],
    path_env: &str,
    pathext: &str,
    cwd: Option<&Path>,
) -> AdapterDiscovery {
    let adapter_id = format!("ext:{extension_id}:{}", contribution.id);
    let label = if contribution.label.trim().is_empty() {
        contribution.id.clone()
    } else {
        contribution.label.clone()
    };
    let hint = if contribution.install_hint.trim().is_empty() {
        format!(
            "Install '{}' or make it available on PATH.",
            contribution.command
        )
    } else {
        contribution.install_hint.clone()
    };
    let mut discovery = AdapterDiscovery {
        adapter_id,
        label,
        searched: vec![contribution.command.clone()],
        install_hint: Some(hint.clone()),
        ..Default::default()
    };
    if let Some(program) = resolve_program_in(&contribution.command, path_env, pathext, cwd) {
        let mut args = contribution.args.clone();
        args.extend(adapter_args.iter().cloned());
        discovery.program = Some(program);
        discovery.args = args;
    } else {
        discovery.error = Some(format!(
            "Adapter executable '{}' for extension {extension_id} was not found. {hint}",
            contribution.command
        ));
    }
    discovery
}

pub fn builtin_launch_configurations(root: &Path) -> Vec<LaunchConfiguration> {
    let mut configurations = Vec::new();
    let has = |name: &str| root.join(name).exists();
    if has("Cargo.toml") {
        configurations.push(LaunchConfiguration {
            name: "Cargo: debug binary".into(),
            adapter: "lldb-dap".into(),
            request: DebugRequestKind::Launch,
            program: Some("${workspaceFolder}/target/debug/${input:binaryName}".into()),
            cwd: Some("${workspaceFolder}".into()),
            framework: Some("cargo".into()),
            ..Default::default()
        });
    }
    if has("pyproject.toml") || has("requirements.txt") || has("setup.py") || has("main.py") || has("app.py") {
        configurations.push(LaunchConfiguration {
            name: "Python: current file".into(),
            adapter: "debugpy".into(),
            request: DebugRequestKind::Launch,
            program: Some("${file}".into()),
            console: Some("internalConsole".into()),
            framework: Some("python".into()),
            ..Default::default()
        });
    }
    if has("package.json") {
        configurations.push(LaunchConfiguration {
            name: "Node: current file".into(),
            adapter: "js-debug".into(),
            request: DebugRequestKind::Launch,
            program: Some("${file}".into()),
            console: Some("internalConsole".into()),
            framework: Some("node".into()),
            ..Default::default()
        });
    }
    if has("go.mod") {
        configurations.push(LaunchConfiguration {
            name: "Go: debug package".into(),
            adapter: "dlv".into(),
            request: DebugRequestKind::Launch,
            program: Some("${workspaceFolder}".into()),
            mode: Some("debug".into()),
            framework: Some("go".into()),
            ..Default::default()
        });
    }
    if has("CMakeLists.txt") || has("Makefile") || has("makefile") {
        configurations.push(LaunchConfiguration {
            name: "C/C++: debug binary".into(),
            adapter: "lldb-dap".into(),
            request: DebugRequestKind::Launch,
            program: None,
            cwd: Some("${workspaceFolder}".into()),
            framework: Some("cpp".into()),
            ..Default::default()
        });
    }
    if std::fs::read_dir(root)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("csproj") || ext.eq_ignore_ascii_case("sln"))
            })
        })
        .unwrap_or(false)
    {
        configurations.push(LaunchConfiguration {
            name: ".NET: debug project".into(),
            adapter: "netcoredbg".into(),
            request: DebugRequestKind::Launch,
            cwd: Some("${workspaceFolder}".into()),
            framework: Some("dotnet".into()),
            ..Default::default()
        });
    }
    configurations
}

pub fn merge_launch_configurations(
    builtin: Vec<LaunchConfiguration>,
    configured: &[LaunchConfiguration],
) -> Vec<LaunchConfiguration> {
    let mut merged: Vec<LaunchConfiguration> = Vec::new();
    for configuration in builtin.into_iter().chain(configured.iter().cloned()) {
        if configuration.name.trim().is_empty() {
            continue;
        }
        if let Some(existing) = merged
            .iter_mut()
            .find(|existing| existing.name.eq_ignore_ascii_case(&configuration.name))
        {
            *existing = configuration;
        } else {
            merged.push(configuration);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_arguments_expand_workspace_and_environment() {
        let root = Path::new(r"C:\proj");
        let mut env = BTreeMap::new();
        env.insert("APP_ENV".into(), "${workspaceFolder}/.env".into());
        let config = LaunchConfiguration {
            name: "Python".into(),
            adapter: "debugpy".into(),
            request: DebugRequestKind::Launch,
            program: Some("${workspaceFolder}/main.py".into()),
            args: vec!["--root=${workspaceFolder}".into(), "${env:NOVA_TEST_FLAG}".into()],
            cwd: Some("%NOVA_TEST_CWD%".into()),
            env,
            stop_on_entry: true,
            extra: BTreeMap::from([("justMyCode".into(), json!(true))]),
            ..Default::default()
        };
        unsafe {
            std::env::set_var("NOVA_TEST_FLAG", "verbose");
            std::env::set_var("NOVA_TEST_CWD", "sub");
        }
        let arguments = config.launch_arguments(Some(root));
        assert_eq!(arguments["request"], "launch");
        assert_eq!(arguments["program"], r"C:\proj/main.py");
        assert_eq!(arguments["args"][0], r"--root=C:\proj");
        assert_eq!(arguments["args"][1], "verbose");
        assert_eq!(arguments["cwd"], "sub");
        assert_eq!(arguments["env"]["APP_ENV"], r"C:\proj/.env");
        assert_eq!(arguments["stopOnEntry"], true);
        assert_eq!(arguments["justMyCode"], true);

        let attach = LaunchConfiguration {
            name: "Attach".into(),
            adapter: "lldb-dap".into(),
            request: DebugRequestKind::Attach,
            attach_pid: Some(4242),
            privileged: true,
            ..Default::default()
        };
        assert!(attach.requires_safety_confirmation());
        let arguments = attach.launch_arguments(None);
        assert_eq!(arguments["request"], "attach");
        assert_eq!(arguments["processId"], 4242);
        assert!(!config.requires_safety_confirmation());
    }

    #[test]
    fn launch_arguments_expand_active_file_variables() {
        let root = Path::new(r"C:\proj");
        let file = root.join("src").join("main.py");
        let config = LaunchConfiguration {
            name: "Python: current file".into(),
            adapter: "debugpy".into(),
            request: DebugRequestKind::Launch,
            program: Some("${file}".into()),
            args: vec![
                "--dir=${fileDirname}".into(),
                "${fileBasename}".into(),
                "${fileBasenameNoExtension}".into(),
                "${fileExtname}".into(),
                "${workspaceFolderBasename}".into(),
            ],
            ..Default::default()
        };
        let arguments = config.launch_arguments_with_file(Some(root), Some(&file));
        assert_eq!(arguments["program"], r"C:\proj\src\main.py");
        assert_eq!(
            arguments["args"],
            json!([
                r"--dir=C:\proj\src",
                "main.py",
                "main",
                ".py",
                "proj"
            ])
        );
        assert_eq!(
            config.launch_arguments_with_file(Some(root), None)["program"],
            ""
        );
    }

    #[test]
    fn adapter_discovery_finds_direct_paths_and_reports_hints_when_missing() {
        let dir = std::env::temp_dir().join(format!("nova-adapter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake-dap.exe");
        std::fs::write(&fake, b"fake").unwrap();
        let discovery = discover_adapter(
            fake.to_string_lossy().as_ref(),
            &["--stdio".into()],
            "",
            ".EXE",
            Some(&dir),
        );
        assert!(discovery.is_available());
        assert_eq!(discovery.program.as_deref(), Some(fake.as_path()));
        assert_eq!(discovery.args, vec!["--stdio".to_string()]);

        let missing = discover_adapter("lldb-dap", &[], "", ".EXE", Some(&dir));
        assert!(!missing.is_available());
        assert!(missing.error.as_deref().unwrap_or_default().contains("not found"));
        assert!(missing.install_hint.is_some());
        assert!(missing.managed_install.is_some());
        assert!(missing.searched.contains(&"lldb-dap".to_string()));

        let spec = adapter_spec("debugpy").unwrap();
        let _ = spec;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn extension_adapter_discovery_resolves_command_from_contribution() {
        let dir = std::env::temp_dir().join(format!("nova-ext-dap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake-ext-dap.exe");
        std::fs::write(&fake, b"fake").unwrap();
        let contribution = crate::extensions::manifest::DebugAdapterContribution {
            id: "sample-dap".into(),
            label: "Sample DAP".into(),
            languages: vec!["sample".into()],
            command: "fake-ext-dap".into(),
            args: vec!["--stdio".into()],
            install_hint: "Install sample-dap".into(),
            launch_configurations: Vec::new(),
        };
        let found = discover_extension_adapter(
            "acme.sample",
            &contribution,
            &["--trace".into()],
            &dir.to_string_lossy(),
            ".exe",
            Some(&dir),
        );
        assert!(found.is_available(), "{found:?}");
        assert_eq!(found.adapter_id, "ext:acme.sample:sample-dap");
        assert_eq!(found.label, "Sample DAP");
        assert_eq!(found.program.as_deref(), Some(fake.as_path()));
        assert_eq!(found.args, vec!["--stdio".to_string(), "--trace".to_string()]);
        assert!(found.install_hint.as_deref().unwrap_or_default().contains("Install sample-dap"));

        let missing = discover_extension_adapter(
            "acme.sample",
            &crate::extensions::manifest::DebugAdapterContribution {
                command: "missing-ext-dap".into(),
                install_hint: "Install missing-ext-dap".into(),
                ..Default::default()
            },
            &[],
            "",
            ".EXE",
            Some(&dir),
        );
        assert!(!missing.is_available());
        assert_eq!(missing.adapter_id, "ext:acme.sample:");
        let error = missing.error.as_deref().unwrap_or_default();
        assert!(error.contains("missing-ext-dap") && error.contains("acme.sample"), "{error}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn builtin_launch_configs_cover_detected_ecosystems_and_merge_overrides() {
        let dir = std::env::temp_dir().join(format!("nova-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]").unwrap();
        std::fs::write(dir.join("main.py"), "").unwrap();
        std::fs::write(dir.join("package.json"), "{}").unwrap();
        std::fs::write(dir.join("go.mod"), "module demo").unwrap();
        std::fs::write(dir.join("CMakeLists.txt"), "").unwrap();
        std::fs::write(dir.join("Demo.csproj"), "<Project/>").unwrap();
        let builtin = builtin_launch_configurations(&dir);
        let adapters: Vec<&str> = builtin.iter().map(|config| config.adapter.as_str()).collect();
        for adapter in ["lldb-dap", "debugpy", "js-debug", "dlv", "netcoredbg"] {
            assert!(adapters.contains(&adapter), "missing {adapter}");
        }
        let custom = LaunchConfiguration {
            name: "cargo: DEBUG BINARY".into(),
            adapter: "custom".into(),
            ..Default::default()
        };
        let merged = merge_launch_configurations(builtin, &[custom]);
        assert!(merged.iter().any(|config| config.adapter == "custom"));
        assert!(!merged.iter().any(|config| config.adapter == "lldb-dap" && config.name.to_lowercase().contains("cargo")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
