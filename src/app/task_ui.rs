use super::task_runner::*;
use super::*;
use crate::settings::{RunConfiguration, TaskDefinition};
use crate::tasks::{TaskDiagnostic, TaskRunStatus};

enum TaskAction {
    RunTask(String),
    RunConfiguration(RunConfiguration),
    NewTask,
    EditTask(Option<usize>, TaskDefinition),
    DeleteTask(usize),
    Refresh,
    RerunLast,
    StopRun(u64),
    RestartRun(u64),
    SelectRun(u64),
    RerunHistory(usize),
    ClearHistory,
    OpenDiagnostic(TaskDiagnostic),
}

fn task_status_color(status: TaskRunStatus, palette: &Palette) -> Color32 {
    match status {
        TaskRunStatus::Running => palette.accent,
        TaskRunStatus::Success => palette.insert,
        TaskRunStatus::Failed(_) => palette.error,
        TaskRunStatus::Stopped => palette.warning,
    }
}

fn format_duration(duration_ms: u64) -> String {
    if duration_ms < 1000 {
        format!("{duration_ms} ms")
    } else {
        format!("{:.1} s", duration_ms as f64 / 1000.0)
    }
}

impl EditorApp {
    pub(super) fn show_task_status_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let _ = ctx;
        let running = self.task_center.running_count();
        let unread = self.task_center.runner.unread_completions;
        let label = if running > 0 {
            format!("Tasks {running} running")
        } else if unread > 0 {
            format!("Tasks {unread} done")
        } else {
            "Tasks".to_owned()
        };
        let icon_color = if running > 0 {
            self.palette.accent
        } else if unread > 0 {
            self.palette.insert
        } else {
            self.palette.muted
        };
        let label_color = if running > 0 {
            Some(self.palette.accent)
        } else if unread > 0 {
            Some(self.palette.insert)
        } else {
            None
        };
        let hover = if let Some((name, status)) = self.task_center.runner.last_completion.clone() {
            format!(
                "Task Center\nRunning: {running}\nLast: {name} — {}",
                status.label()
            )
        } else {
            format!("Task Center\nRunning: {running}\nRun tasks, view output and problems")
        };
        if status_bar_button(
            ui,
            &label,
            StatusBarIcon::Dot(icon_color),
            label_color,
            true,
            &self.palette,
        )
        .on_hover_text(hover)
        .clicked()
        {
            if unread > 0 && running == 0 {
                self.task_focus_task_output();
            } else {
                self.task_open_task_center(TaskCenterTab::Output);
            }
        }
        let background = self.task_center.running_background_count();
        if background > 0 {
            if status_bar_button(
                ui,
                &format!("{background} background"),
                StatusBarIcon::None,
                Some(self.palette.muted),
                true,
                &self.palette,
            )
            .on_hover_text("Background tasks are running. Click to manage them.")
            .clicked()
            {
                self.task_open_task_center(TaskCenterTab::Output);
            }
        }
    }

    pub(super) fn show_task_ui(&mut self, ctx: &egui::Context) {
        if self.task_center.task_center_open {
            self.show_task_center(ctx);
        }
        if self.task_center.task_editor.is_some() {
            self.show_task_editor(ctx);
        }
        if self.task_center.input_prompt.is_some() {
            self.show_task_input_prompt(ctx);
        }
        if self.task_center.terminal_manager_open {
            self.show_terminal_manager(ctx);
        }
        if self.task_center.terminal_diagnostics_open {
            self.show_terminal_diagnostics(ctx);
        }
    }

    fn task_feedback_label(&self, ui: &mut egui::Ui) {
        if let Some(feedback) = self.task_center.task_feedback.as_ref() {
            let color = if feedback.to_ascii_lowercase().contains("error")
                || feedback.to_ascii_lowercase().contains("fail")
                || feedback.to_ascii_lowercase().contains("not found")
                || feedback.to_ascii_lowercase().contains("could not")
                || feedback.to_ascii_lowercase().contains("unknown")
            {
                self.palette.error
            } else {
                self.palette.muted
            };
            ui.label(RichText::new(feedback).size(11.5).color(color));
        }
    }

    pub(super) fn show_task_center(&mut self, ctx: &egui::Context) {
        let tasks = self.task_all_tasks();
        let configurations = self.task_run_configurations(&tasks);
        let palette = self.palette;
        let mut visible = self.task_center.task_center_open;
        let mut actions: Vec<TaskAction> = Vec::new();
        let mut selected_tab = self.task_center.task_tab;
        egui::Window::new("Task Center")
            .open(&mut visible)
            .collapsible(false)
            .default_size([900.0, 600.0])
            .min_size([680.0, 420.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for tab in TaskCenterTab::ALL {
                        let count = match tab {
                            TaskCenterTab::Tasks => tasks.len(),
                            TaskCenterTab::Configurations => configurations.len(),
                            TaskCenterTab::Output => self.task_center.runner.runs.len(),
                            TaskCenterTab::History => self.task_center.history.len(),
                            TaskCenterTab::Problems => self
                                .task_center
                                .runner
                                .runs
                                .iter()
                                .map(|run| run.diagnostics.len())
                                .sum(),
                        };
                        let label = format!("{} ({count})", tab.label());
                        let selected = selected_tab == tab;
                        let response = ui.selectable_label(
                            selected,
                            RichText::new(label)
                                .strong()
                                .color(if selected { palette.accent } else { palette.muted }),
                        );
                        if response.clicked() {
                            selected_tab = tab;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Rerun last").clicked() {
                            actions.push(TaskAction::RerunLast);
                        }
                        if self.task_center.running_count() > 0 && ui.button("Stop all").clicked() {
                            self.task_stop_all_runs();
                        }
                    });
                });
                ui.separator();
                if selected_tab == TaskCenterTab::Output {
                    self.task_center.runner.unread_completions = 0;
                }
                self.task_feedback_label(ui);
                match selected_tab {
                    TaskCenterTab::Tasks => {
                        ui.horizontal(|ui| {
                            if ui.button("New task").clicked() {
                                actions.push(TaskAction::NewTask);
                            }
                            if ui.button("Refresh detected").clicked() {
                                actions.push(TaskAction::Refresh);
                            }
                            ui.label(
                                RichText::new(
                                    "Configured tasks override detected tasks with the same name.",
                                )
                                .small()
                                .color(palette.muted),
                            );
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("task-center-tasks")
                            .max_height(470.0)
                            .show(ui, |ui| {
                                if tasks.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "No tasks found. Add a workspace task or open a project with a build system.",
                                        )
                                        .color(palette.muted),
                                    );
                                }
                                for task in &tasks {
                                    let source = self.task_task_source(&task.name);
                                    let configured_index = self
                                        .workspace_settings
                                        .tasks
                                        .iter()
                                        .position(|candidate| {
                                            candidate.name.eq_ignore_ascii_case(&task.name)
                                        });
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(egui::Stroke::new(1.0, palette.border))
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&task.name)
                                                        .strong()
                                                        .color(palette.text),
                                                );
                                                ui.label(
                                                    RichText::new(source)
                                                        .small()
                                                        .color(palette.muted),
                                                );
                                                if task.background {
                                                    ui.label(
                                                        RichText::new("background")
                                                            .small()
                                                            .color(palette.warning),
                                                    );
                                                }
                                                if !task.group.is_empty() {
                                                    ui.label(
                                                        RichText::new(&task.group)
                                                            .small()
                                                            .color(palette.accent),
                                                    );
                                                }
                                                if !task.problem_matcher.is_empty() {
                                                    ui.label(
                                                        RichText::new(&task.problem_matcher)
                                                            .small()
                                                            .color(palette.muted),
                                                    );
                                                }
                                                if !task.depends_on.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "needs {}",
                                                            task.depends_on.join(", ")
                                                        ))
                                                        .small()
                                                        .color(palette.muted),
                                                    );
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if ui.button("Run").clicked() {
                                                            actions.push(TaskAction::RunTask(
                                                                task.name.clone(),
                                                            ));
                                                        }
                                                        match configured_index {
                                                            Some(index) => {
                                                                if ui.button("Edit").clicked() {
                                                                    actions.push(
                                                                        TaskAction::EditTask(
                                                                            Some(index),
                                                                            task.clone(),
                                                                        ),
                                                                    );
                                                                }
                                                                if ui.small_button("Delete").clicked() {
                                                                    actions.push(
                                                                        TaskAction::DeleteTask(index),
                                                                    );
                                                                }
                                                            }
                                                            None => {
                                                                if ui
                                                                    .button("Customize")
                                                                    .on_hover_text(
                                                                        "Create an editable workspace task from this detected task",
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    actions.push(
                                                                        TaskAction::EditTask(
                                                                            None,
                                                                            task.clone(),
                                                                        ),
                                                                    );
                                                                }
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            ui.label(
                                                RichText::new(task.command_line())
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(palette.muted),
                                            );
                                        });
                                    ui.add_space(6.0);
                                }
                            });
                    }
                    TaskCenterTab::Configurations => {
                        egui::ScrollArea::vertical()
                            .id_salt("task-center-configs")
                            .max_height(480.0)
                            .show(ui, |ui| {
                                if configurations.is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "No run configurations. Configured run/debug/test/bench/lint configurations and generated presets appear here.",
                                        )
                                        .color(palette.muted),
                                    );
                                }
                                for configuration in &configurations {
                                    egui::Frame::NONE
                                        .fill(palette.surface)
                                        .stroke(egui::Stroke::new(1.0, palette.border))
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .inner_margin(egui::Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&configuration.name)
                                                        .strong()
                                                        .color(palette.text),
                                                );
                                                ui.label(
                                                    RichText::new(configuration.kind.label())
                                                        .small()
                                                        .color(palette.accent),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "task: {}",
                                                        configuration.task
                                                    ))
                                                    .small()
                                                    .color(palette.muted),
                                                );
                                                if !configuration.pre_launch_task.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "pre-launch: {}",
                                                            configuration.pre_launch_task
                                                        ))
                                                        .small()
                                                        .color(palette.warning),
                                                    );
                                                }
                                                if !configuration.inputs.is_empty() {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{} input(s)",
                                                            configuration.inputs.len()
                                                        ))
                                                        .small()
                                                        .color(palette.muted),
                                                    );
                                                }
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if ui.button("Run").clicked() {
                                                            actions.push(
                                                                TaskAction::RunConfiguration(
                                                                    configuration.clone(),
                                                                ),
                                                            );
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(6.0);
                                }
                            });
                    }
                    TaskCenterTab::Output => {
                        let running: Vec<(u64, String)> = self
                            .task_center
                            .runner
                            .runs
                            .iter()
                            .filter(|run| run.status.is_running())
                            .map(|run| (run.id, run.name.clone()))
                            .collect();
                        if !running.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("Running:").small().color(palette.muted));
                                for (id, name) in running {
                                    ui.label(
                                        RichText::new(format!("● {name}"))
                                            .small()
                                            .color(palette.accent),
                                    );
                                    if ui.small_button("Stop").clicked() {
                                        actions.push(TaskAction::StopRun(id));
                                    }
                                }
                            });
                        }
                        let selected_id = self.task_center.selected_run.or(self.task_center.runner.active_run);
                        egui::ScrollArea::horizontal()
                            .id_salt("task-run-tabs")
                            .max_height(32.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    for run in self.task_center.runner.runs.iter().rev() {
                                        let label = format!("{} · {}", run.name, run.status.label());
                                        let selected = selected_id == Some(run.id);
                                        let color =
                                            task_status_color(run.status, &palette);
                                        if ui
                                            .selectable_label(
                                                selected,
                                                RichText::new(label).small().color(color),
                                            )
                                            .clicked()
                                        {
                                            actions.push(TaskAction::SelectRun(run.id));
                                        }
                                    }
                                });
                            });
                        let run = selected_id
                            .and_then(|id| {
                                self.task_center
                                    .runner
                                    .runs
                                    .iter()
                                    .find(|run| run.id == id)
                            })
                            .or_else(|| self.task_center.runner.runs.last());
                        if let Some(run) = run {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(&run.name)
                                        .strong()
                                        .color(task_status_color(run.status, &palette)),
                                );
                                ui.label(
                                    RichText::new(run.status.label())
                                        .small()
                                        .color(task_status_color(run.status, &palette)),
                                );
                                ui.label(
                                    RichText::new(format_duration(run.elapsed_ms()))
                                        .small()
                                        .color(palette.muted),
                                );
                                if run.is_background {
                                    ui.label(
                                        RichText::new("background")
                                            .small()
                                            .color(palette.warning),
                                    );
                                }
                                if !run.matcher_name.is_empty() {
                                    ui.label(
                                        RichText::new(format!(
                                            "matcher {} · {} problem(s)",
                                            run.matcher_name,
                                            run.diagnostics.len()
                                        ))
                                        .small()
                                        .color(palette.muted),
                                    );
                                }
                                if let Some(config) = run.config_name.as_ref() {
                                    ui.label(
                                        RichText::new(format!("configuration {config}"))
                                            .small()
                                            .color(palette.muted),
                                    );
                                }
                                if run.status.is_running() && ui.small_button("Stop").clicked() {
                                    actions.push(TaskAction::StopRun(run.id));
                                }
                                if ui
                                    .small_button(if run.is_background {
                                        "Restart"
                                    } else {
                                        "Rerun"
                                    })
                                    .clicked()
                                {
                                    actions.push(TaskAction::RestartRun(run.id));
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{}  ·  {}",
                                    run.command_line,
                                    run.cwd.display()
                                ))
                                .monospace()
                                .size(11.0)
                                .color(palette.muted),
                            );
                            ui.add_space(4.0);
                            egui::Frame::NONE
                                .fill(palette.bg)
                                .stroke(egui::Stroke::new(1.0, palette.border))
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    egui::ScrollArea::both()
                                        .id_salt("task-output-body")
                                        .max_height(340.0)
                                        .stick_to_bottom(true)
                                        .show(ui, |ui| {
                                            if run.output.is_empty() {
                                                ui.label(
                                                    RichText::new(if run.status.is_running() {
                                                        "Waiting for output…"
                                                    } else {
                                                        "No output"
                                                    })
                                                    .monospace()
                                                    .color(palette.muted),
                                                );
                                            } else {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&run.output)
                                                            .monospace()
                                                            .size(12.0)
                                                            .color(palette.text),
                                                    )
                                                    .extend(),
                                                );
                                            }
                                        });
                                });
                        } else {
                            ui.label(
                                RichText::new("No task runs yet. Run a task to see its output.")
                                    .color(palette.muted),
                            );
                        }
                    }
                    TaskCenterTab::History => {
                        ui.horizontal(|ui| {
                            if ui.button("Rerun last").clicked() {
                                actions.push(TaskAction::RerunLast);
                            }
                            if ui.button("Clear history").clicked() {
                                actions.push(TaskAction::ClearHistory);
                            }
                            ui.label(
                                RichText::new("Task history persists across sessions.")
                                    .small()
                                    .color(palette.muted),
                            );
                        });
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .id_salt("task-center-history")
                            .max_height(460.0)
                            .show(ui, |ui| {
                                if self.task_center.history.is_empty() {
                                    ui.label(
                                        RichText::new("No task history yet.")
                                            .color(palette.muted),
                                    );
                                }
                                for (index, entry) in self.task_center.history.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(if entry.success { "✔" } else { "✘" })
                                                .color(if entry.success {
                                                    palette.insert
                                                } else {
                                                    palette.error
                                                }),
                                        );
                                        ui.label(
                                            RichText::new(&entry.name)
                                                .strong()
                                                .color(palette.text),
                                        );
                                        ui.label(
                                            RichText::new(&entry.status)
                                                .small()
                                                .color(if entry.success {
                                                    palette.insert
                                                } else {
                                                    palette.muted
                                                }),
                                        );
                                        ui.label(
                                            RichText::new(format_duration(entry.duration_ms))
                                                .small()
                                                .color(palette.muted),
                                        );
                                        ui.label(
                                            RichText::new(&entry.command_line)
                                                .monospace()
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.small_button("Rerun").clicked() {
                                                    actions.push(TaskAction::RerunHistory(index));
                                                }
                                            },
                                        );
                                    });
                                }
                            });
                    }
                    TaskCenterTab::Problems => {
                        let problems: Vec<(u64, usize, TaskDiagnostic)> = self
                            .task_center
                            .runner
                            .runs
                            .iter()
                            .rev()
                            .flat_map(|run| {
                                run.diagnostics
                                    .iter()
                                    .cloned()
                                    .enumerate()
                                    .map(move |(index, diagnostic)| (run.id, index, diagnostic))
                            })
                            .collect();
                        if problems.is_empty() {
                            ui.label(
                                RichText::new(
                                    "No task problems. Problem matchers turn compiler, linter, test and build output into clickable diagnostics.",
                                )
                                .color(palette.muted),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!(
                                    "{} problem(s) from task output — click to open",
                                    problems.len()
                                ))
                                .small()
                                .color(palette.muted),
                            );
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .id_salt("task-center-problems")
                                .max_height(450.0)
                                .show(ui, |ui| {
                                    for (_, _, diagnostic) in &problems {
                                        let color = match diagnostic.severity {
                                            crate::tasks::TaskSeverity::Error => palette.error,
                                            crate::tasks::TaskSeverity::Warning => palette.warning,
                                            crate::tasks::TaskSeverity::Info => palette.accent,
                                        };
                                        let label = format!(
                                            "{}  {}:{}:{}  [{}]  {}",
                                            match diagnostic.severity {
                                                crate::tasks::TaskSeverity::Error => "✖",
                                                crate::tasks::TaskSeverity::Warning => "⚠",
                                                crate::tasks::TaskSeverity::Info => "ℹ",
                                            },
                                            diagnostic.path.display(),
                                            diagnostic.line,
                                            diagnostic.column,
                                            diagnostic.severity.label(),
                                            diagnostic.message
                                        );
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(label)
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(color),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            actions.push(TaskAction::OpenDiagnostic(
                                                diagnostic.clone(),
                                            ));
                                        }
                                    }
                                });
                        }
                    }
                }
            });
        self.task_center.task_center_open = visible;
        if !visible {
            self.task_center.task_tab = selected_tab;
            return;
        }
        self.task_center.task_tab = selected_tab;
        for action in actions {
            match action {
                TaskAction::RunTask(name) => {
                    self.task_center.selected_task = Some(name.clone());
                    self.task_start_task_by_name(&name);
                }
                TaskAction::RunConfiguration(configuration) => {
                    self.task_center.selected_configuration = Some(configuration.name.clone());
                    self.task_start_configuration_prompt(configuration);
                }
                TaskAction::NewTask => {
                    self.task_edit_task(None, TaskDefinition::default());
                }
                TaskAction::EditTask(index, task) => {
                    let mut task = task;
                    if index.is_none() {
                        task.name = format!("{} (custom)", task.name);
                    }
                    self.task_edit_task(index, task);
                }
                TaskAction::DeleteTask(index) => {
                    self.task_delete_task(index);
                }
                TaskAction::Refresh => {
                    self.task_center.detected_root = None;
                    let root = self.workspace.root().map(Path::to_path_buf);
                    self.task_center.refresh_detected(root.as_deref());
                    self.task_center.task_feedback = Some("Detected tasks refreshed".into());
                }
                TaskAction::RerunLast => self.task_rerun_last_task(),
                TaskAction::StopRun(id) => self.task_stop_run(id),
                TaskAction::RestartRun(id) => self.task_restart_run(id),
                TaskAction::SelectRun(id) => {
                    self.task_center.selected_run = Some(id);
                    self.task_center.runner.active_run = Some(id);
                }
                TaskAction::RerunHistory(index) => self.task_rerun_history(index),
                TaskAction::ClearHistory => {
                    self.task_center.history.clear();
                    let history = self.task_center.history.clone();
                    save_history_for_editor(self, &history);
                    self.status = "Task history cleared".to_owned();
                }
                TaskAction::OpenDiagnostic(diagnostic) => {
                    self.task_open_diagnostic(diagnostic);
                }
            }
        }
    }

    pub(super) fn show_task_editor(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        let mut save = false;
        let mut cancel = false;
        let Some(editor) = self.task_center.task_editor.as_mut() else {
            return;
        };
        let title = if editor.index.is_some() {
            "Edit task"
        } else {
            "New task"
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("Workspace task definition stored in .nova/settings.json")
                        .small()
                        .color(palette.muted),
                );
                ui.horizontal(|ui| {
                    ui.label("Name");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.draft.name)
                            .desired_width(360.0)
                            .hint_text("build"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Command");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.draft.command)
                            .desired_width(360.0)
                            .hint_text("cargo"),
                    );
                });
                ui.label(RichText::new("Arguments (one per line)").small().color(palette.muted));
                ui.add(
                    egui::TextEdit::multiline(&mut editor.args_text)
                        .desired_rows(3)
                        .desired_width(520.0)
                        .hint_text("build\n--workspace"),
                );
                ui.horizontal(|ui| {
                    ui.label("Working directory");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.draft.cwd)
                            .desired_width(360.0)
                            .hint_text("${workspaceFolder} or relative path"),
                    );
                });
                ui.label(RichText::new("Environment (KEY=VALUE per line)").small().color(palette.muted));
                ui.add(
                    egui::TextEdit::multiline(&mut editor.env_text)
                        .desired_rows(3)
                        .desired_width(520.0)
                        .hint_text("RUST_LOG=debug"),
                );
                ui.horizontal(|ui| {
                    ui.label("Shell");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.draft.shell)
                            .desired_width(140.0)
                            .hint_text("powershell / bash / cmd"),
                    );
                    ui.label("Group");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.draft.group)
                            .desired_width(130.0)
                            .hint_text("build / test / lint"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Problem matcher");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.draft.problem_matcher)
                            .desired_width(180.0)
                            .hint_text("$rustc / $tsc / $gcc / $java / $cmake / $msbuild"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Depends on");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.depends_text)
                            .desired_width(380.0)
                            .hint_text("comma-separated task names"),
                    );
                });
                ui.checkbox(&mut editor.draft.background, "Background task (long-running service)");
                ui.label(
                    RichText::new("Variables: ${workspaceFolder}, ${file}, ${fileDirname}, ${env:NAME}, ${input:id}")
                        .small()
                        .color(palette.muted),
                );
                if let Some(error) = editor.error.as_ref() {
                    ui.label(RichText::new(error).color(palette.error));
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Save task").clicked() {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.task_center.task_editor = None;
            return;
        }
        if save {
            self.task_save_task_editor();
        }
    }

    pub(super) fn show_task_input_prompt(&mut self, ctx: &egui::Context) {
        let palette = self.palette;
        let mut submit = false;
        let mut cancel = false;
        let Some(prompt) = self.task_center.input_prompt.as_mut() else {
            return;
        };
        let title = format!("Run {}", prompt.configuration.name);
        let mut focus_next = prompt.focus_id.clone();
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .default_width(420.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("Task: {}", prompt.configuration.task))
                        .small()
                        .color(palette.muted),
                );
                for input in prompt.configuration.inputs.clone() {
                    let label = if input.prompt.trim().is_empty() {
                        input.id.clone()
                    } else {
                        input.prompt.clone()
                    };
                    ui.label(label);
                    let value = prompt.values.entry(input.id.clone()).or_default();
                    let response = ui.add(
                        egui::TextEdit::singleline(value)
                            .desired_width(380.0)
                            .hint_text(&input.default),
                    );
                    if focus_next.as_deref() == Some(input.id.as_str()) {
                        response.request_focus();
                        focus_next = None;
                    }
                    if response.lost_focus()
                        && ui.input(|input| input.key_pressed(Key::Enter))
                    {
                        submit = true;
                    }
                }
                prompt.focus_id = focus_next;
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("Run task").clicked() {
                        submit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.task_center.input_prompt = None;
            return;
        }
        if submit {
            self.task_submit_input_prompt();
        }
    }
}
