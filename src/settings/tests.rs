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
fn settings_migration_handles_every_historical_version() {
    let defaults = EditorConfig::default();
    for version in 0..CURRENT_SETTINGS_VERSION {
        let legacy_language_key = if version < 3 { "PY" } else { "py" };
        let missing_legacy_defaults = version == 0;
        let legacy_ui_values = version < 4;
        let raw = format!(
            r#"{{
                "settings_version": {version},
                "line_height": {},
                "backup_limit": {},
                "chord_timeout_ms": {},
                "font_fallbacks": "{}",
                "language_settings": {{"{legacy_language_key}": {{"tab_size": 2}}}},
                "ui": {{"ui_scale": {}, "locale": "{}"}},
                "diagnostics": {{"log_max_kb": {}, "log_keep_files": {}}},
                "keys": {{
                    "save": " Ctrl+Alt+S ",
                    "custom": {{
                        "save": " Ctrl+Shift+X ",
                        " toggle_comment ": " Ctrl+/ ",
                        "": "ignored",
                        "surround_selection": " Alt+S "
                    }},
                    "scopes": {{ " save ": "editor", "": "global" }}
                }}
            }}"#,
            if missing_legacy_defaults { "0.0" } else { "1.5" },
            if missing_legacy_defaults { "0" } else { "9" },
            if missing_legacy_defaults { "0" } else { "777" },
            if missing_legacy_defaults { "" } else { "Consolas" },
            if legacy_ui_values { "0.25" } else { "1.25" },
            if legacy_ui_values { " " } else { "fr" },
            if legacy_ui_values { "0" } else { "64" },
            if legacy_ui_values { "0" } else { "2" },
        );
        let mut config: EditorConfig =
            serde_json::from_str(&raw).expect("historical config deserializes");
        assert_eq!(config.settings_version, version);
        assert!(config.migrate());
        assert_eq!(config.settings_version, CURRENT_SETTINGS_VERSION);
        if missing_legacy_defaults {
            assert_eq!(config.line_height, defaults.line_height);
            assert_eq!(config.backup_limit, defaults.backup_limit);
            assert_eq!(config.chord_timeout_ms, defaults.chord_timeout_ms);
            assert_eq!(config.font_fallbacks, defaults.font_fallbacks);
        } else {
            assert_eq!(config.line_height, 1.5);
            assert_eq!(config.backup_limit, 9);
            assert_eq!(config.chord_timeout_ms, 777);
            assert_eq!(config.font_fallbacks, "Consolas");
        }
        assert!(config.language_settings.contains_key("py"));
        assert!(!config.language_settings.contains_key("PY"));
        if legacy_ui_values {
            assert_eq!(config.ui.ui_scale, defaults.ui.ui_scale);
            assert_eq!(config.ui.locale, defaults.ui.locale);
            assert_eq!(config.diagnostics.log_max_kb, defaults.diagnostics.log_max_kb);
            assert_eq!(
                config.diagnostics.log_keep_files,
                defaults.diagnostics.log_keep_files
            );
        } else {
            assert_eq!(config.ui.ui_scale, 1.25);
            assert_eq!(config.ui.locale, "fr");
            assert_eq!(config.diagnostics.log_max_kb, 64);
            assert_eq!(config.diagnostics.log_keep_files, 2);
        }
        assert_eq!(config.keys.save, "Ctrl+Shift+X");
        assert_eq!(config.keys.toggle_comment, "Ctrl+/");
        assert!(!config.keys.custom.contains_key("save"));
        assert!(!config.keys.custom.contains_key(" toggle_comment "));
        assert!(!config.keys.custom.contains_key(""));
        assert_eq!(
            config.keys.custom.get("surround_selection").map(String::as_str),
            Some("Alt+S")
        );
        assert_eq!(
            config.keys.scopes.get("save"),
            Some(&CommandScope::Editor)
        );
        assert!(!config.keys.scopes.contains_key(""));
        assert!(!config.migrate());
    }

    let current: EditorConfig = serde_json::from_str(&format!(
        r#"{{
            "settings_version": {CURRENT_SETTINGS_VERSION},
            "line_height": 1.5,
            "language_settings": {{"py": {{"tab_size": 2}}}},
            "ui": {{"ui_scale": 1.25, "locale": "fr"}},
            "diagnostics": {{"log_max_kb": 64, "log_keep_files": 2}}
        }}"#
    ))
    .expect("current config deserializes");
    assert_eq!(current.ui.ui_scale, 1.25);
    assert_eq!(current.ui.locale, "fr");
    assert_eq!(current.diagnostics.log_max_kb, 64);
    assert_eq!(current.diagnostics.log_keep_files, 2);
}

#[test]
fn keybinding_migration_is_idempotent_and_preserves_custom_commands() {
    let mut keys: Keybindings = serde_json::from_str(
        r#"{
            "definition": " F12 ",
            "custom": {
                "save": "Ctrl+Alt+S",
                "custom_command": " Ctrl+K Ctrl+Alt+C ",
                " custom_command ": "Ctrl+Alt+D"
            },
            "scopes": {"custom_command": "editor"}
        }"#,
    )
    .expect("legacy keybindings deserialize");
    assert_eq!(keys.binding_for("save").as_deref(), Some("Ctrl+Alt+S"));
    assert!(keys.migrate());
    assert_eq!(keys.save, "Ctrl+Alt+S");
    assert_eq!(keys.definition, "F12");
    assert!(!keys.custom.contains_key("save"));
    // Duplicate trimmed ids keep the first entry in deterministic map order.
    assert_eq!(keys.custom.len(), 1);
    assert!(keys.custom.contains_key("custom_command"));
    assert_eq!(
        keys.custom.get("custom_command").map(String::as_str),
        Some("Ctrl+Alt+D")
    );
    assert_eq!(
        keys.scopes.get("custom_command"),
        Some(&CommandScope::Editor)
    );
    assert!(!keys.migrate());
}

#[test]
fn task_config_allowed_commands_round_trip_with_default() {
    let default_config: TaskConfig = serde_json::from_str("{}").expect("task defaults");
    assert!(default_config.allowed_commands.is_empty());
    let config: TaskConfig = serde_json::from_str(
        r#"{"allowed_commands":["cargo","python*"]}"#,
    )
    .expect("task allowlist");
    assert_eq!(config.allowed_commands, vec!["cargo", "python*"]);
    let value = serde_json::to_value(&config).expect("serialize tasks");
    assert_eq!(value["allowed_commands"][0], json_string("cargo"));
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
