use super::*;

impl EditorApp {
    pub(super) fn show_settings_terminal_ui(&mut self, ui: &mut egui::Ui) {
        let palette = self.palette;
        ui.separator();
        ui.label(
            RichText::new("Terminal")
                .strong()
                .size(13.5)
                .color(palette.text),
        );
        let terminal = &mut self.settings_draft.terminal;
        ui.label("Default shell used when no profile is configured.");
        ui.horizontal_wrapped(|ui| {
            ui.label("Shell");
            for shell in [
                settings::TerminalShell::PowerShell,
                settings::TerminalShell::Pwsh,
                settings::TerminalShell::Cmd,
                settings::TerminalShell::Bash,
                settings::TerminalShell::Wsl,
                settings::TerminalShell::Custom,
            ] {
                ui.selectable_value(&mut terminal.shell, shell, shell.label());
            }
        });
        if terminal.shell == settings::TerminalShell::Custom {
            ui.horizontal(|ui| {
                ui.label("Command line");
                ui.add(
                    egui::TextEdit::singleline(&mut terminal.custom_command)
                        .hint_text("program and arguments, e.g. nu.exe")
                        .desired_width(360.0),
                );
            });
        }
        ui.label(format!("Command: {}", terminal.command_line()));

        ui.add_space(6.0);
        ui.label(
            RichText::new("Profiles")
                .strong()
                .color(palette.text),
        );
        ui.label(
            RichText::new(
                "Profiles define shell, arguments, working directory, environment, icon and color. WSL and remote profiles show filesystem boundary warnings.",
            )
            .small()
            .color(palette.muted),
        );
        let default_label = terminal
            .effective_profiles()
            .into_iter()
            .find(|profile| profile.id.eq_ignore_ascii_case(terminal.default_profile.trim()))
            .map(|profile| profile.display_name().to_owned())
            .unwrap_or_else(|| "Automatic (first profile)".to_owned());
        egui::ComboBox::from_id_salt("terminal-default-profile")
            .selected_text(format!("Default profile: {default_label}"))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(terminal.default_profile.trim().is_empty(), "Automatic")
                    .clicked()
                {
                    terminal.default_profile.clear();
                }
                for profile in terminal.profiles.clone() {
                    let selected = terminal
                        .default_profile
                        .eq_ignore_ascii_case(profile.id.trim());
                    if ui
                        .selectable_label(selected, format!("{} ({})", profile.display_name(), profile.id))
                        .clicked()
                    {
                        terminal.default_profile = profile.id.clone();
                    }
                }
            });

        let mut remove_index: Option<usize> = None;
        let config_snapshot = terminal.clone();
        for (index, profile) in terminal.profiles.iter_mut().enumerate() {
            let is_default = terminal.default_profile.eq_ignore_ascii_case(profile.id.trim());
            egui::Frame::NONE
                .fill(palette.surface)
                .stroke(egui::Stroke::new(
                    1.0,
                    if is_default { palette.accent } else { palette.border },
                ))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Profile {}", index + 1)).strong());
                        if is_default {
                            ui.label(
                                RichText::new("default")
                                    .small()
                                    .color(palette.accent),
                            );
                        }
                        ui.with_layout(rtl_end_layout(), |ui| {
                            if ui.small_button("Remove").clicked() {
                                remove_index = Some(index);
                            }
                            if !is_default && ui.small_button("Set default").clicked() {
                                terminal.default_profile = profile.id.clone();
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("ID");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.id)
                                .desired_width(130.0)
                                .hint_text("pwsh"),
                        );
                        ui.label("Name");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.name)
                                .desired_width(170.0)
                                .hint_text("PowerShell 7"),
                        );
                        ui.label("Icon");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.icon)
                                .desired_width(50.0)
                                .hint_text("⚡"),
                        );
                        ui.label("Color");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.color)
                                .desired_width(80.0)
                                .hint_text("#78beff"),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Shell");
                        for shell in [
                            settings::TerminalShell::PowerShell,
                            settings::TerminalShell::Pwsh,
                            settings::TerminalShell::Cmd,
                            settings::TerminalShell::Bash,
                            settings::TerminalShell::Wsl,
                            settings::TerminalShell::Custom,
                        ] {
                            ui.selectable_value(&mut profile.shell, shell, shell.label());
                        }
                    });
                    if profile.shell == settings::TerminalShell::Custom {
                        ui.horizontal(|ui| {
                            ui.label("Command");
                            ui.add(
                                egui::TextEdit::singleline(&mut profile.custom_command)
                                    .desired_width(380.0)
                                    .hint_text("wsl.exe or custom shell"),
                            );
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Args");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.args)
                                .desired_width(320.0)
                                .hint_text("-NoExit -WorkingDirectory ."),
                        );
                        ui.checkbox(&mut profile.remote, "Remote/WSL filesystem");
                    });
                    ui.horizontal(|ui| {
                        ui.label("Working dir");
                        ui.add(
                            egui::TextEdit::singleline(&mut profile.cwd)
                                .desired_width(380.0)
                                .hint_text("${workspaceFolder} or C:\\Projects"),
                        );
                    });
                    let mut env_text = profile
                        .env
                        .iter()
                        .map(|(key, value)| format!("{key}={value}"))
                        .collect::<Vec<_>>()
                        .join("; ");
                    ui.horizontal(|ui| {
                        ui.label("Env");
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut env_text)
                                .desired_width(420.0)
                                .hint_text("KEY=value; OTHER=1"),
                        );
                        if response.changed() {
                            let mut parsed = std::collections::BTreeMap::new();
                            for part in env_text.split(';') {
                                if let Some((key, value)) = part.split_once('=') {
                                    let key = key.trim();
                                    if !key.is_empty() {
                                        parsed.insert(key.to_owned(), value.trim().to_owned());
                                    }
                                }
                            }
                            profile.env = parsed;
                        }
                    });
                    ui.label(
                        RichText::new(format!("Command: {}", profile.command_line_with(&config_snapshot)))
                            .small()
                            .monospace()
                            .color(palette.muted),
                    );
                });
            ui.add_space(6.0);
        }
        if let Some(index) = remove_index {
            let removed = terminal.profiles.remove(index);
            if terminal
                .default_profile
                .eq_ignore_ascii_case(removed.id.trim())
            {
                terminal.default_profile.clear();
            }
        }
        if ui.button("Add profile").clicked() {
            let index = terminal.profiles.len() + 1;
            let shell = terminal.shell;
            let custom = terminal.custom_command.clone();
            terminal.profiles.push(settings::TerminalProfile {
                id: format!("profile-{index}"),
                name: format!("Profile {index}"),
                shell,
                custom_command: custom,
                ..Default::default()
            });
        }

        ui.add_space(8.0);
        ui.label(RichText::new("Appearance & input").strong().color(palette.text));
        ui.horizontal(|ui| {
            ui.label("Scrollback lines");
            ui.add(
                egui::DragValue::new(&mut terminal.scrollback)
                    .range(500..=200_000)
                    .speed(100),
            );
            ui.label("Font size");
            ui.add(
                egui::DragValue::new(&mut terminal.font_size)
                    .range(6.0..=48.0)
                    .speed(0.25),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Cursor");
            for style in settings::TerminalCursorStyle::ALL {
                ui.selectable_value(&mut terminal.cursor_style, style, style.label());
            }
            ui.label("Bell");
            for behavior in settings::TerminalBellBehavior::ALL {
                ui.selectable_value(&mut terminal.bell_behavior, behavior, behavior.label());
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Right click");
            for behavior in settings::TerminalRightClick::ALL {
                ui.selectable_value(&mut terminal.right_click, behavior, behavior.label());
            }
        });
        ui.checkbox(&mut terminal.copy_on_select, "Copy selection on select");
        ui.checkbox(
            &mut terminal.multiline_paste_confirm,
            "Confirm multiline paste before sending",
        );
        ui.checkbox(
            &mut terminal.shell_integration,
            "Shell integration (prompt markers, command boundaries, exit codes, cwd detection)",
        );
        ui.horizontal(|ui| {
            ui.label("WSL mount root");
            ui.add(
                egui::TextEdit::singleline(&mut terminal.wsl_mount_root)
                    .desired_width(320.0)
                    .hint_text("C:/Users/you"),
            );
        });
        ui.label(
            RichText::new(
                "Shell integration is applied to new terminals without changing the system ExecutionPolicy. Full-screen programs are left untouched.",
            )
            .small()
            .color(palette.muted),
        );

        ui.add_space(8.0);
        ui.label(RichText::new("Tasks").strong().color(palette.text));
        ui.checkbox(
            &mut self.settings_draft.tasks.auto_save_before_tasks,
            "Auto-save modified files before running tasks",
        );
        ui.label(
            RichText::new(
                "Allowed task commands (one pattern per line; empty allows any command after workspace trust)",
            )
            .small()
            .color(palette.muted),
        );
        let mut allowed_commands = self
            .settings_draft
            .tasks
            .allowed_commands
            .join("\n");
        let response = ui.add(
            egui::TextEdit::multiline(&mut allowed_commands)
                .desired_rows(3)
                .desired_width(380.0)
                .hint_text("cargo\npython*\ngit status *"),
        );
        if response.changed() {
            self.settings_draft.tasks.allowed_commands = allowed_commands
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
        }
        ui.label(
            RichText::new(
                "Task definitions, run configurations, dependencies, problem matchers and history are managed from the Task Center.",
            )
            .small()
            .color(palette.muted),
        );
    }
}
