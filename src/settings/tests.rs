use super::*;

#[test]
fn config_defaults_missing_values_and_exposes_keybindings() {
    let config: EditorConfig =
        serde_json::from_str(r#"{"font_size":18.0,"keys":{"quick_open":"Ctrl+O"}}"#)
            .expect("deserialize partial config");

    assert_eq!(config.font_size, 18.0);
    assert_eq!(config.keys.quick_open, "Ctrl+O");
    assert_eq!(config.keys.find_in_files, "Ctrl+Shift+F");
    assert_eq!(config.keys.open_file, "Ctrl+O");
    assert_eq!(config.keys.open_workspace, "Ctrl+Shift+O");
    assert_eq!(config.keys.definition, "F12");
    assert!(config.autosave);
    assert!(config.vim_mode);
    assert_eq!(config.indent_size, 4);
    assert_eq!(config.keys.save_as, "Ctrl+Shift+S");
    assert_eq!(config.keys.markdown_preview, "Ctrl+Shift+V");
    assert_eq!(config.keys.split_editor, "Ctrl+\\");
    assert!(config.python.interpreter.is_empty());
    assert_eq!(
        config.lsp.type_checking_mode,
        TypeCheckingMode::ServerDefault
    );
    assert!(config.lsp.extra_paths.is_empty());
    assert!(config.lsp.server_settings.is_empty());
    assert_eq!(config.terminal, TerminalConfig::default());
}

#[test]
fn python_interpreter_setting_round_trips() {
    let config: EditorConfig = serde_json::from_str(
        r#"{"python":{"interpreter":"C:\\workspace\\.venv\\Scripts\\python.exe"}}"#,
    )
    .expect("deserialize python config");
    assert_eq!(
        config.python.interpreter,
        r"C:\workspace\.venv\Scripts\python.exe"
    );

    let value = serde_json::to_value(&config).expect("serialize config");
    assert_eq!(
        value["python"]["interpreter"],
        json_string(r"C:\workspace\.venv\Scripts\python.exe")
    );
}

#[test]
fn language_server_settings_round_trip() {
    let config: EditorConfig = serde_json::from_str(
        r#"{"lsp":{"type_checking_mode":"strict","extra_paths":"libs\nvendor","server_settings":"{\"rust-analyzer\":{\"checkOnSave\":true}}"}}"#,
    )
    .expect("deserialize language server config");
    assert_eq!(config.lsp.type_checking_mode, TypeCheckingMode::Strict);
    assert_eq!(config.lsp.extra_paths, "libs\nvendor");
    assert!(config.lsp.server_settings.contains("rust-analyzer"));
    assert_eq!(TypeCheckingMode::ServerDefault.server_value(), None);
    assert_eq!(TypeCheckingMode::Basic.server_value(), Some("basic"));
    assert_eq!(TypeCheckingMode::Strict.server_value(), Some("strict"));
}

#[test]
fn terminal_shell_profile_round_trips() {
    let config: EditorConfig = serde_json::from_str(
        r#"{"terminal":{"shell":"pwsh","custom_command":"nu.exe --login"}}"#,
    )
    .expect("deserialize terminal config");
    assert_eq!(config.terminal.shell, TerminalShell::Pwsh);
    assert_eq!(config.terminal.command_line(), "pwsh.exe -NoLogo");
    let custom = TerminalConfig {
        shell: TerminalShell::Custom,
        custom_command: "bash.exe -i".to_owned(),
        ..TerminalConfig::default()
    };
    let value = serde_json::to_value(&custom).expect("serialize terminal config");
    assert_eq!(value["shell"], json_string("custom"));
    assert_eq!(value["custom_command"], json_string("bash.exe -i"));
}

fn json_string(value: &str) -> serde_json::Value {
    serde_json::Value::String(value.to_owned())
}

#[test]
fn terminal_profiles_round_trip_and_validate() {
    let config: TerminalConfig = serde_json::from_str(
        r##"{
            "profiles": [
                {"id":"dev","name":"Dev","shell":"pwsh","args":"-NoExit","cwd":"sub","env":{"A":"1"},"icon":"$","color":"#34d399"},
                {"id":"wsl","name":"Ubuntu","shell":"wsl","remote":true}
            ],
            "default_profile": "dev",
            "scrollback": 8000,
            "font_size": 15.5,
            "cursor_style": "bar",
            "bell_behavior": "off",
            "copy_on_select": true,
            "right_click": "paste",
            "multiline_paste_confirm": false,
            "shell_integration": false,
            "wsl_mount_root": "//wsl$"
        }"##,
    )
    .expect("deserialize terminal config");
    assert_eq!(config.profiles.len(), 2);
    assert_eq!(config.default_profile, "dev");
    assert_eq!(config.scrollback, 8000);
    assert_eq!(config.font_size, 15.5);
    assert_eq!(config.cursor_style, TerminalCursorStyle::Bar);
    assert_eq!(config.bell_behavior, TerminalBellBehavior::Off);
    assert!(config.copy_on_select);
    assert_eq!(config.right_click, TerminalRightClick::Paste);
    assert!(!config.multiline_paste_confirm);
    assert!(!config.shell_integration);
    assert_eq!(config.wsl_mount_root, "//wsl$");
    let dev = config.active_profile(None);
    assert_eq!(dev.id, "dev");
    assert_eq!(dev.command_line_with(&config), "pwsh.exe -NoLogo -NoExit");
    assert_eq!(dev.env.get("A").map(String::as_str), Some("1"));
    assert_eq!(dev.icon, "$");
    assert!(!dev.uses_remote_filesystem());
    assert_eq!(config.active_profile(Some("WSL")).id, "wsl");
    assert_eq!(config.active_profile(Some("missing")).id, "dev");
    assert!(config.validate_profiles().is_ok());
    let encoded = serde_json::to_string(&config).expect("serialize terminal config");
    let decoded: TerminalConfig = serde_json::from_str(&encoded).expect("round trip");
    assert_eq!(decoded, config);

    let mut invalid = config.clone();
    invalid.profiles[0].id = "  ".into();
    assert!(invalid.validate_profiles().unwrap_err().contains("need an id"));
    invalid.profiles[0].id = "WSL".into();
    assert!(invalid.validate_profiles().unwrap_err().contains("Duplicate"));
    invalid.profiles[0].id = "dev".into();
    invalid.profiles[0].name = String::new();
    assert!(invalid.validate_profiles().unwrap_err().contains("needs a name"));
    invalid.profiles[0].name = "Dev".into();
    invalid.default_profile = "ghost".into();
    assert!(invalid.validate_profiles().unwrap_err().contains("not found"));
    invalid.default_profile = "dev".into();
    invalid.scrollback = 499;
    assert!(invalid.validate_profiles().unwrap_err().contains("scrollback"));
    invalid.scrollback = 200_001;
    assert!(!invalid.scrollback_range_valid());
    invalid.scrollback = 200_000;
    assert!(invalid.scrollback_range_valid());
    invalid.font_size = 5.9;
    assert!(invalid.validate_profiles().unwrap_err().contains("font size"));
    invalid.font_size = 48.1;
    assert!(!invalid.font_size_range_valid());
    invalid.font_size = 48.0;
    assert!(invalid.validate_profiles().is_ok());

    let fallback = TerminalConfig {
        shell: TerminalShell::Cmd,
        custom_command: "  ".into(),
        ..TerminalConfig::default()
    };
    let defaults = fallback.effective_profiles();
    assert_eq!(defaults.len(), 1);
    assert_eq!(defaults[0].id, "default");
    assert_eq!(defaults[0].shell, TerminalShell::Cmd);
    assert_eq!(fallback.active_profile(Some("nope")).id, "default");
    let task_config: TaskConfig = serde_json::from_str("{}").expect("task defaults");
    assert!(task_config.auto_save_before_tasks);
    let task_config: TaskConfig =
        serde_json::from_str(r#"{"auto_save_before_tasks":false}"#).expect("task override");
    assert!(!task_config.auto_save_before_tasks);
}

#[test]
fn workspace_settings_skip_unset_fields_and_merge_server_json() {
    let root = std::env::temp_dir().join(format!(
        "nova-workspace-settings-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let saved = WorkspaceSettings {
        font_size: Some(19.0),
        format_on_save: Some(false),
        inlay_hints: Some(false),
        lsp_type_checking_mode: Some(TypeCheckingMode::Strict),
        lsp_extra_paths: Some("libs\nvendor".to_owned()),
        lsp_server_settings: Some(
            r#"{"rust-analyzer":{"checkOnSave":false},"pyright":{"analysis":{"diagnosticMode":"workspace"}}}"#
                .to_owned(),
        ),
        ..Default::default()
    };
    save_workspace_settings(&root, &saved).expect("save workspace settings");
    let raw = std::fs::read_to_string(workspace_settings_path(&root)).unwrap();
    assert!(raw.contains("font_size"));
    assert!(!raw.contains("word_wrap"));
    assert!(!raw.contains("indent_size"));
    let loaded = load_workspace_settings(&root)
        .expect("load workspace settings")
        .expect("settings file exists");
    assert_eq!(loaded, saved);
    assert!(!loaded.is_empty());

    let mut base = EditorConfig::default();
    base.lsp.server_settings =
        r#"{"rust-analyzer":{"checkOnSave":true,"diagnostics":false},"other":{"keep":1}}"#
            .to_owned();
    let applied = loaded.apply_to(&base);
    assert_eq!(applied.font_size, 19.0);
    assert_eq!(applied.word_wrap, base.word_wrap);
    assert_eq!(applied.indent_size, base.indent_size);
    assert!(!applied.format_on_save);
    assert!(!applied.inlay_hints);
    assert_eq!(applied.lsp.type_checking_mode, TypeCheckingMode::Strict);
    assert_eq!(applied.lsp.extra_paths, "libs\nvendor");
    let merged: serde_json::Value =
        serde_json::from_str(&applied.lsp.server_settings).unwrap();
    assert_eq!(merged["rust-analyzer"]["checkOnSave"], false);
    assert_eq!(merged["rust-analyzer"]["diagnostics"], false);
    assert_eq!(merged["other"]["keep"], 1);
    assert_eq!(
        merged["pyright"]["analysis"]["diagnosticMode"],
        "workspace"
    );
    save_workspace_settings(&root, &saved).expect("overwrite workspace settings");
    let entries: Vec<_> = std::fs::read_dir(root.join(".nova"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, ["settings.json"]);

    std::fs::write(workspace_settings_path(&root), "{not json").unwrap();
    assert!(load_workspace_settings(&root).is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn switching_provider_updates_default_cli_but_preserves_custom_commands() {
    let mut config = AiConfig::default();
    config.set_provider(AiProvider::Qoder);
    assert_eq!(config.provider, AiProvider::Qoder);
    assert_eq!(config.command, "qoder");
    assert_eq!(config.arguments, "-p");

    config.command = "my-qoder".to_owned();
    config.set_provider(AiProvider::GitHubCopilot);
    assert_eq!(config.provider, AiProvider::GitHubCopilot);
    assert_eq!(config.command, "my-qoder");
    assert_eq!(config.arguments, "-p");

    config.set_provider(AiProvider::CustomCommand);
    assert_eq!(config.provider, AiProvider::CustomCommand);
    assert_eq!(config.command, "my-qoder");
}
