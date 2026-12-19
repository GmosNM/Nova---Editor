use super::*;

enum TerminalManagerAction {
    Focus(u64),
    Duplicate(u64),
    Restart(u64),
    Stop(u64),
    Rerun(u64),
    Close(u64),
    NewSession(String),
}

fn parse_manager_color(value: &str) -> Option<Color32> {
    let text = value.trim().trim_start_matches('#');
    if text.len() != 6 {
        return None;
    }
    let red = u8::from_str_radix(&text[0..2], 16).ok()?;
    let green = u8::from_str_radix(&text[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&text[4..6], 16).ok()?;
    Some(Color32::from_rgb(red, green, blue))
}

impl EditorApp {
    pub(super) fn show_terminal_manager(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        let infos = self.terminal.session_infos();
        let active_id = self.terminal.active_session_id();
        let profiles = self.config.terminal.effective_profiles();
        let default_profile = self.config.terminal.default_profile.clone();
        let split = self.terminal.split_enabled();
        let ratio = self.terminal.split_ratio();
        let mut visible = self.task_center.terminal_manager_open;
        let mut actions: Vec<TerminalManagerAction> = Vec::new();
        egui::Window::new("Terminal Manager")
            .open(&mut visible)
            .collapsible(false)
            .default_size([720.0, 520.0])
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("New terminal:").small().color(palette.muted));
                    for profile in &profiles {
                        let label = if profile.icon.trim().is_empty() {
                            profile.display_name().to_owned()
                        } else {
                            format!("{} {}", profile.icon, profile.display_name())
                        };
                        if ui.button(label).clicked() {
                            actions.push(TerminalManagerAction::NewSession(profile.id.clone()));
                        }
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "{} terminal session(s) · default profile: {} · split panes: {} ({:.0}%)",
                        infos.len(),
                        if default_profile.trim().is_empty() {
                            "automatic"
                        } else {
                            default_profile.as_str()
                        },
                        if split { "on" } else { "off" },
                        ratio * 100.0
                    ))
                    .small()
                    .color(palette.muted),
                );
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("terminal-manager-sessions")
                    .max_height(420.0)
                    .show(ui, |ui| {
                        if infos.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No terminal sessions. Create one with a profile above.",
                                )
                                .color(palette.muted),
                            );
                        }
                        for info in &infos {
                            egui::Frame::NONE
                                .fill(palette.surface)
                                .stroke(egui::Stroke::new(
                                    1.0,
                                    if Some(info.id) == active_id {
                                        palette.accent
                                    } else {
                                        palette.border
                                    },
                                ))
                                .corner_radius(egui::CornerRadius::same(7))
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let dot = parse_manager_color(&info.color)
                                            .unwrap_or(palette.accent);
                                        ui.label(RichText::new("●").color(dot));
                                        ui.label(
                                            RichText::new(&info.title)
                                                .strong()
                                                .color(palette.text),
                                        );
                                        ui.label(
                                            RichText::new(&info.profile_name)
                                                .small()
                                                .color(palette.muted),
                                        );
                                        ui.label(
                                            RichText::new(&info.shell_label)
                                                .small()
                                                .color(palette.muted),
                                        );
                                        if info.remote {
                                            ui.label(
                                                RichText::new("remote/WSL")
                                                    .small()
                                                    .color(palette.warning),
                                            );
                                        }
                                        ui.label(
                                            RichText::new(if info.alive {
                                                "running"
                                            } else {
                                                "exited"
                                            })
                                            .small()
                                            .color(if info.alive {
                                                palette.insert
                                            } else {
                                                palette.error
                                            }),
                                        );
                                        if Some(info.id) == active_id {
                                            ui.label(
                                                RichText::new("active")
                                                    .small()
                                                    .color(palette.accent),
                                            );
                                        }
                                    });
                                    if let Some(cwd) = info.working_directory.as_ref() {
                                        ui.label(
                                            RichText::new(cwd.display().to_string())
                                                .monospace()
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    }
                                    if let Some(command) = info.running_command.as_ref() {
                                        ui.label(
                                            RichText::new(format!("Running: {command}"))
                                                .small()
                                                .color(palette.warning),
                                        );
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "{} command(s) tracked · scrollback {} lines{}",
                                            info.commands.len(),
                                            info.scrollback_limit,
                                            info.last_exit_code
                                                .map(|code| format!(" · last exit {code}"))
                                                .unwrap_or_default()
                                        ))
                                        .small()
                                        .color(palette.muted),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        if ui.small_button("Focus").clicked() {
                                            actions.push(TerminalManagerAction::Focus(info.id));
                                        }
                                        if ui.small_button("Duplicate").clicked() {
                                            actions.push(TerminalManagerAction::Duplicate(info.id));
                                        }
                                        if ui.small_button("Restart").clicked() {
                                            actions.push(TerminalManagerAction::Restart(info.id));
                                        }
                                        if ui.small_button("Stop").clicked() {
                                            actions.push(TerminalManagerAction::Stop(info.id));
                                        }
                                        if ui.small_button("Rerun last command").clicked() {
                                            actions.push(TerminalManagerAction::Rerun(info.id));
                                        }
                                        if ui.small_button("Close").clicked() {
                                            actions.push(TerminalManagerAction::Close(info.id));
                                        }
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    });
            });
        self.task_center.terminal_manager_open = visible;
        for action in actions {
            match action {
                TerminalManagerAction::Focus(id) => {
                    if self.terminal.focus_session(id) {
                        self.task_center.terminal_manager_open = false;
                        self.status = "Focused terminal session".to_owned();
                    }
                }
                TerminalManagerAction::Duplicate(id) => {
                    if self.terminal.duplicate_session(id).is_some() {
                        self.status = "Duplicated terminal session".to_owned();
                    }
                }
                TerminalManagerAction::Restart(id) => {
                    self.terminal.restart_session(id);
                    self.status = "Restarted terminal session".to_owned();
                }
                TerminalManagerAction::Stop(id) => {
                    self.terminal.stop_session(id);
                    self.status = "Stopped terminal session".to_owned();
                }
                TerminalManagerAction::Rerun(id) => {
                    if self.terminal.rerun_last_command(id) {
                        self.status = "Reran last terminal command".to_owned();
                    } else {
                        self.status = "No previous command to rerun".to_owned();
                    }
                }
                TerminalManagerAction::Close(id) => {
                    if self.terminal.close_session_by_id(id) {
                        self.status = "Closed terminal session".to_owned();
                    }
                }
                TerminalManagerAction::NewSession(profile_id) => {
                    self.terminal.create_session_with_profile(&profile_id);
                    self.status = "Opened terminal with profile".to_owned();
                }
            }
        }
    }
}
