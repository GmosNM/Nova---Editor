use super::*;
use crate::debug::{
    ConsoleLevel, DebugSession, DebugState, LaunchConfiguration, SourceBreakpoint, StackFrameInfo,
    VariableInfo, WatchValue,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DebugTab {
    #[default]
    Variables,
    Watch,
    Console,
    Breakpoints,
    Sources,
    Logs,
}

impl DebugTab {
    const ALL: [DebugTab; 6] = [
        DebugTab::Variables,
        DebugTab::Watch,
        DebugTab::Console,
        DebugTab::Breakpoints,
        DebugTab::Sources,
        DebugTab::Logs,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Variables => "Variables",
            Self::Watch => "Watch",
            Self::Console => "Console",
            Self::Breakpoints => "Breakpoints",
            Self::Sources => "Sources",
            Self::Logs => "Logs",
        }
    }
}

pub(super) struct BreakpointEditor {
    pub(super) original: SourceBreakpoint,
    pub(super) condition: String,
    pub(super) hit_condition: String,
    pub(super) log_message: String,
}

pub(super) struct VariableEditor {
    pub(super) reference: i64,
    pub(super) name: String,
    pub(super) value: String,
}

#[derive(Default)]
pub(super) struct DebugUiState {
    pub(super) tab: DebugTab,
    pub(super) selected_config: usize,
    pub(super) editing_breakpoint: Option<BreakpointEditor>,
    pub(super) variable_edit: Option<VariableEditor>,
    pub(super) new_function: String,
    pub(super) watch_input: String,
    pub(super) console_input: String,
    pub(super) hover_target: Option<CursorPosition>,
    pub(super) hover_key: Option<(usize, usize, String)>,
    pub(super) last_feedback: Option<String>,
    pub(super) last_revealed_frame: Option<i64>,
}

enum DebugAction {
    StartConfig(usize),
    HideSidebar,
    Continue,
    Pause,
    Next,
    StepIn,
    StepOut,
    Restart,
    Stop,
    SelectSession(u64),
    CloseSession(u64),
    SelectThread(i64),
    SelectFrame(i64),
    ExpandVariable(i64),
    SetNextStatement(i64),
    AddWatch,
    RemoveWatch(usize),
    EvaluateConsole,
    ToggleBreakpointAtCursor,
    EditBreakpoint(SourceBreakpoint),
    ToggleBreakpointEnabled(SourceBreakpoint),
    RemoveBreakpoint(PathBuf, usize),
    ClearBreakpoints,
    AddFunction,
    RemoveFunction(String),
    ToggleExceptionFilter(String, bool),
    RequestSources,
    OpenSource(PathBuf, usize),
    RefreshDiscoveries,
}

fn variable_rows(
    ui: &mut egui::Ui,
    session: &DebugSession,
    variables: &[VariableInfo],
    reference: i64,
    depth: usize,
    palette: &Palette,
    actions: &mut Vec<DebugAction>,
    edit_target: &mut Option<VariableEditor>,
) {
    for (index, variable) in variables.iter().enumerate() {
        ui.push_id((reference, index), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * 12.0);
                let has_children = variable.variables_reference > 0;
                let expanded = has_children && session.loaded_scopes.contains(&variable.variables_reference);
                if has_children {
                    if ui.small_button(if expanded { "▾" } else { "▸" }).clicked() && !expanded {
                        actions.push(DebugAction::ExpandVariable(variable.variables_reference));
                    }
                } else {
                    ui.add_space(18.0);
                }
                let value_text = match variable.type_name.as_deref() {
                    Some(type_name) => format!("{}: {} = {}", variable.name, type_name, variable.value),
                    None => format!("{} = {}", variable.name, variable.value),
                };
                ui.label(
                    RichText::new(value_text)
                        .monospace()
                        .size(11.5)
                        .color(palette.text),
                );
                if session.capabilities.set_variable
                    && ui.small_button("edit").on_hover_text("Set variable value").clicked()
                {
                    *edit_target = Some(VariableEditor {
                        reference,
                        name: variable.name.clone(),
                        value: variable.value.clone(),
                    });
                }
            });
            if variable.variables_reference > 0
                && session.loaded_scopes.contains(&variable.variables_reference)
            {
                let children = session.variable_children(variable.variables_reference);
                if !children.is_empty() {
                    variable_rows(
                        ui,
                        session,
                        children,
                        variable.variables_reference,
                        depth + 1,
                        palette,
                        actions,
                        edit_target,
                    );
                }
            }
        });
    }
}

impl EditorApp {
    pub(super) fn show_debug_side_panel(&mut self, root_ui: &mut egui::Ui) {
        if !self.debug.sidebar_open {
            return;
        }
        let palette = self.palette;
        let mut actions: Vec<DebugAction> = Vec::new();
        let debug = &self.debug;
        let ui_state = &mut self.debug_ui;
        let panel = if rtl_ui() {
            egui::Panel::left("debug-sidebar")
        } else {
            egui::Panel::right("debug-sidebar")
        };
        panel
            .default_size(360.0)
            .min_size(280.0)
            .resizable(true)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(root_ui, |ui| {
                rtl_root_ui(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("DEBUG")
                            .strong()
                            .size(11.0)
                            .color(palette.muted),
                    );
                    if let Some(session) = debug.active() {
                        ui.label(
                            RichText::new(format!("{} · {}", session.name, session.state.label()))
                                .size(11.0)
                                .color(match session.state {
                                    DebugState::Stopped => palette.warning,
                                    DebugState::Running | DebugState::Starting => palette.accent,
                                    DebugState::Error => palette.error,
                                    DebugState::Terminated => palette.muted,
                                }),
                        );
                    }
                    ui.with_layout(rtl_end_layout(), |ui| {
                        if ui.small_button("×").on_hover_text("Hide debug sidebar").clicked() {
                            actions.push(DebugAction::HideSidebar);
                        }
                    });
                });
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(8.0);
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            let state = debug.active_state();
                            let paused = state == DebugState::Stopped;
                            if ui
                                .add_enabled(
                                    state == DebugState::Running || state == DebugState::Starting,
                                    egui::Button::new("Pause"),
                                )
                                .clicked()
                            {
                                actions.push(DebugAction::Pause);
                            }
                            if ui
                                .add_enabled(paused, egui::Button::new("Continue"))
                                .clicked()
                            {
                                actions.push(DebugAction::Continue);
                            }
                            if ui
                                .add_enabled(paused, egui::Button::new("Next"))
                                .on_hover_text("Step over")
                                .clicked()
                            {
                                actions.push(DebugAction::Next);
                            }
                            if ui
                                .add_enabled(paused, egui::Button::new("Into"))
                                .on_hover_text("Step into")
                                .clicked()
                            {
                                actions.push(DebugAction::StepIn);
                            }
                            if ui
                                .add_enabled(paused, egui::Button::new("Out"))
                                .on_hover_text("Step out")
                                .clicked()
                            {
                                actions.push(DebugAction::StepOut);
                            }
                            if ui
                                .add_enabled(debug.active().is_some(), egui::Button::new("Restart"))
                                .clicked()
                            {
                                actions.push(DebugAction::Restart);
                            }
                            if ui
                                .add_enabled(debug.active().is_some(), egui::Button::new("Stop"))
                                .clicked()
                            {
                                actions.push(DebugAction::Stop);
                            }
                        });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let session_label = debug
                                .active()
                                .map(|session| format!("{} · {}", session.name, session.state.label()))
                                .unwrap_or_else(|| "No debug session".to_owned());
                            egui::ComboBox::from_id_salt("debug-session-picker")
                                .selected_text(session_label)
                                .width(170.0)
                                .show_ui(ui, |ui| {
                                    for session in &debug.sessions {
                                        if ui
                                            .selectable_label(
                                                debug.active_session == Some(session.id),
                                                format!("{} [{}]", session.name, session.state.label()),
                                            )
                                            .clicked()
                                        {
                                            actions.push(DebugAction::SelectSession(session.id));
                                        }
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("#{}", session.id))
                                                    .size(10.0)
                                                    .color(palette.muted),
                                            );
                                            if ui.small_button("Close session").clicked() {
                                                actions.push(DebugAction::CloseSession(session.id));
                                            }
                                        });
                                    }
                                });
                            if ui.button("Refresh adapters").clicked() {
                                actions.push(DebugAction::RefreshDiscoveries);
                            }
                        });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            if debug.launch_configs.is_empty() {
                                ui.label(
                                    RichText::new("Open a workspace to detect launch configurations")
                                        .size(11.0)
                                        .color(palette.muted),
                                );
                            } else {
                                let index = ui_state
                                    .selected_config
                                    .min(debug.launch_configs.len() - 1);
                                ui_state.selected_config = index;
                                let selected_name = debug.launch_configs[index].name.clone();
                                egui::ComboBox::from_id_salt("debug-config-picker")
                                    .selected_text(selected_name)
                                    .width(190.0)
                                    .show_ui(ui, |ui| {
                                        for (idx, config) in debug.launch_configs.iter().enumerate() {
                                            ui.selectable_value(
                                                &mut ui_state.selected_config,
                                                idx,
                                                format!("{} ({})", config.name, config.request_name()),
                                            );
                                        }
                                    });
                                if ui.button("Start").on_hover_text("Start selected debug configuration").clicked() {
                                    actions.push(DebugAction::StartConfig(index));
                                }
                            }
                        });

                        if let Some(feedback) = debug.feedback.as_deref() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.add_space(8.0);
                                let lower = feedback.to_lowercase();
                                let color = if lower.contains("error")
                                    || lower.contains("crash")
                                    || lower.contains("not found")
                                    || lower.contains("failed")
                                    || lower.contains("could not")
                                {
                                    palette.error
                                } else {
                                    palette.muted
                                };
                                ui.label(RichText::new(feedback).size(11.0).color(color));
                            });
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(8.0);
                            for tab in DebugTab::ALL {
                                let selected = ui_state.tab == tab;
                                if ui
                                    .selectable_label(
                                        selected,
                                        RichText::new(tab.label())
                                            .size(11.5)
                                            .color(if selected { palette.accent } else { palette.muted }),
                                    )
                                    .clicked()
                                {
                                    ui_state.tab = tab;
                                }
                            }
                        });
                        ui.separator();
                        ui.add_space(4.0);

                        match ui_state.tab {
                            DebugTab::Variables => {
                                if let Some(session) = debug.active() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(8.0);
                                        let thread_label = session
                                            .threads
                                            .iter()
                                            .find(|thread| Some(thread.id) == session.selected_thread)
                                            .map(|thread| thread.name.clone())
                                            .unwrap_or_else(|| "Thread".to_owned());
                                        egui::ComboBox::from_id_salt("debug-thread-picker")
                                            .selected_text(thread_label)
                                            .width(180.0)
                                            .show_ui(ui, |ui| {
                                                for thread in &session.threads {
                                                    if ui
                                                        .selectable_label(
                                                            session.selected_thread == Some(thread.id),
                                                            &thread.name,
                                                        )
                                                        .clicked()
                                                    {
                                                        actions.push(DebugAction::SelectThread(thread.id));
                                                    }
                                                }
                                            });
                                        if let Some(frame) = session.selected_frame() {
                                            if session.capabilities.goto_targets
                                                && ui
                                                    .button("Set next statement")
                                                    .on_hover_text("Jump the instruction pointer to the selected frame")
                                                    .clicked()
                                            {
                                                actions.push(DebugAction::SetNextStatement(frame.id));
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("CALL STACK")
                                                .strong()
                                                .size(10.5)
                                                .color(palette.muted),
                                        );
                                    });
                                    egui::ScrollArea::vertical()
                                        .id_salt("debug-call-stack")
                                        .max_height(170.0)
                                        .show(ui, |ui| {
                                            if session.frames.is_empty() {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(12.0);
                                                    ui.label(
                                                        RichText::new("No stack frames yet")
                                                            .size(11.0)
                                                            .color(palette.muted),
                                                    );
                                                });
                                            }
                                            for frame in &session.frames {
                                                let location = frame
                                                    .source
                                                    .as_ref()
                                                    .and_then(|path| path.file_name())
                                                    .map(|name| format!("{}:{}", name.to_string_lossy(), frame.line))
                                                    .unwrap_or_default();
                                                let label = if location.is_empty() {
                                                    frame.name.clone()
                                                } else {
                                                    format!("{}  {}", frame.name, location)
                                                };
                                                ui.horizontal(|ui| {
                                                    ui.add_space(8.0);
                                                    if ui
                                                        .selectable_label(
                                                            session.selected_frame == Some(frame.id),
                                                            RichText::new(label)
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(palette.text),
                                                        )
                                                        .clicked()
                                                    {
                                                        actions.push(DebugAction::SelectFrame(frame.id));
                                                    }
                                                });
                                            }
                                        });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("VARIABLES")
                                                .strong()
                                                .size(10.5)
                                                .color(palette.muted),
                                        );
                                    });
                                    if session.scopes.is_empty() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(12.0);
                                            ui.label(
                                                RichText::new(if session.state == DebugState::Stopped {
                                                    "Loading scopes..."
                                                } else {
                                                    "Pause execution to inspect variables"
                                                })
                                                .size(11.0)
                                                .color(palette.muted),
                                            );
                                        });
                                    }
                                    for scope in &session.scopes {
                                        ui.push_id(("debug-scope", scope.variables_reference), |ui| {
                                            egui::CollapsingHeader::new(
                                                RichText::new(&scope.name)
                                                    .strong()
                                                    .size(11.0)
                                                    .color(palette.text),
                                            )
                                            .default_open(true)
                                            .show(ui, |ui| {
                                                let variables = session.variables.get(&scope.variables_reference);
                                                match variables {
                                                    Some(variables) if !variables.is_empty() => variable_rows(
                                                        ui,
                                                        session,
                                                        variables,
                                                        scope.variables_reference,
                                                        0,
                                                        &palette,
                                                        &mut actions,
                                                        &mut ui_state.variable_edit,
                                                    ),
                                                    Some(_) => {
                                                        ui.label(
                                                            RichText::new("(empty)")
                                                                .size(11.0)
                                                                .color(palette.muted),
                                                        );
                                                    }
                                                    None => {
                                                        ui.label(
                                                            RichText::new("Loading...")
                                                                .size(11.0)
                                                                .color(palette.muted),
                                                        );
                                                    }
                                                }
                                            });
                                        });
                                    }
                                } else {
                                    ui.add_space(8.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Start a launch configuration or attach to a process to inspect threads, call stacks and variables.")
                                                .size(11.5)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                                ui.add_space(8.0);
                                if !debug.breakpoints_path.is_some() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Breakpoints persist in .nova/breakpoints.json when a workspace folder is open.")
                                                .size(10.5)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                            }
                            DebugTab::Watch => {
                                ui.horizontal(|ui| {
                                    ui.add_space(8.0);
                                    let response = ui.add(
                                        egui::TextEdit::singleline(&mut ui_state.watch_input)
                                            .hint_text("Expression")
                                            .desired_width(190.0),
                                    );
                                    let enter = response.lost_focus()
                                        && ui.input(|input| input.key_pressed(Key::Enter));
                                    if ui.button("Add watch").clicked() || enter {
                                        actions.push(DebugAction::AddWatch);
                                    }
                                });
                                ui.add_space(4.0);
                                if let Some(session) = debug.active() {
                                    if session.watch_values.is_empty() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(10.0);
                                            ui.label(
                                                RichText::new("No watch expressions")
                                                    .size(11.0)
                                                    .color(palette.muted),
                                            );
                                        });
                                    }
                                    for (index, watch) in session.watch_values.iter().enumerate() {
                                        render_watch(
                                            ui,
                                            watch,
                                            index,
                                            palette,
                                            &mut actions,
                                        );
                                    }
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Watches are evaluated while paused")
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                            }
                            DebugTab::Console => {
                                if let Some(session) = debug.active() {
                                    egui::ScrollArea::vertical()
                                        .id_salt("debug-console")
                                        .max_height(260.0)
                                        .show(ui, |ui| {
                                            if session.console.is_empty() {
                                                ui.horizontal(|ui| {
                                                    ui.add_space(10.0);
                                                    ui.label(
                                                        RichText::new("Debug console is empty")
                                                            .size(11.0)
                                                            .color(palette.muted),
                                                    );
                                                });
                                            }
                                            for entry in &session.console {
                                                let (color, prefix) = match entry.level {
                                                    ConsoleLevel::Input => (palette.accent, ""),
                                                    ConsoleLevel::Output => (palette.text, ""),
                                                    ConsoleLevel::Error => (palette.error, ""),
                                                    ConsoleLevel::Info => (palette.muted, ""),
                                                };
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.add_space(8.0);
                                                    ui.label(
                                                        RichText::new(format!("{prefix}{}", entry.text))
                                                            .monospace()
                                                            .size(11.0)
                                                            .color(color),
                                                    );
                                                });
                                            }
                                        });
                                    ui.horizontal(|ui| {
                                        ui.add_space(8.0);
                                        let response = ui.add(
                                            egui::TextEdit::singleline(&mut ui_state.console_input)
                                                .hint_text("Evaluate expression")
                                                .desired_width(200.0),
                                        );
                                        let enter = response.lost_focus()
                                            && ui.input(|input| input.key_pressed(Key::Enter));
                                        if ui.button("Evaluate").clicked() || enter {
                                            actions.push(DebugAction::EvaluateConsole);
                                        }
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Start a debug session to open the console")
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                            }
                            DebugTab::Breakpoints => {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_space(8.0);
                                    if ui.button("Add at cursor").clicked() {
                                        actions.push(DebugAction::ToggleBreakpointAtCursor);
                                    }
                                    if !debug.breakpoints.source.is_empty() && ui.button("Clear all").clicked() {
                                        actions.push(DebugAction::ClearBreakpoints);
                                    }
                                });
                                ui.add_space(4.0);
                                for breakpoint in &debug.breakpoints.source {
                                    render_breakpoint_row(ui, breakpoint, palette, &mut actions);
                                }
                                if debug.breakpoints.source.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Click the gutter or press the breakpoint shortcut to add a line breakpoint.")
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("FUNCTION BREAKPOINTS")
                                            .strong()
                                            .size(10.5)
                                            .color(palette.muted),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.add_space(8.0);
                                    let response = ui.add(
                                        egui::TextEdit::singleline(&mut ui_state.new_function)
                                            .hint_text("Function name")
                                            .desired_width(190.0),
                                    );
                                    let enter = response.lost_focus()
                                        && ui.input(|input| input.key_pressed(Key::Enter));
                                    if ui.button("Add").clicked() || enter {
                                        actions.push(DebugAction::AddFunction);
                                    }
                                });
                                for function in &debug.breakpoints.function {
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        let mark = if function.verified { "●" } else { "○" };
                                        let mut label = format!("{mark} {}", function.name);
                                        if let Some(condition) = function.condition.as_deref() {
                                            label.push_str(&format!(" if {condition}"));
                                        }
                                        ui.label(RichText::new(label).monospace().size(11.0).color(palette.text));
                                        if ui.small_button("Remove").clicked() {
                                            actions.push(DebugAction::RemoveFunction(function.name.clone()));
                                        }
                                    });
                                }
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new("EXCEPTION BREAKPOINTS")
                                            .strong()
                                            .size(10.5)
                                            .color(palette.muted),
                                    );
                                });
                                let filters = debug
                                    .active()
                                    .map(|session| debug.available_exception_filters(session))
                                    .unwrap_or_else(|| {
                                        vec![
                                            ("uncaught".into(), "Uncaught Exceptions".into()),
                                            ("raised".into(), "Raised Exceptions".into()),
                                        ]
                                    });
                                for (id, label) in filters {
                                    let mut enabled = debug
                                        .breakpoints
                                        .exception_filters
                                        .iter()
                                        .any(|filter| filter == &id);
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        if ui.checkbox(&mut enabled, &label).changed() {
                                            actions.push(DebugAction::ToggleExceptionFilter(id.clone(), enabled));
                                        }
                                    });
                                }
                            }
                            DebugTab::Sources => {
                                ui.horizontal(|ui| {
                                    ui.add_space(8.0);
                                    if ui.button("Refresh loaded sources").clicked() {
                                        actions.push(DebugAction::RequestSources);
                                    }
                                });
                                ui.add_space(4.0);
                                if let Some(session) = debug.active() {
                                    if session.loaded_sources.is_empty() {
                                        ui.horizontal(|ui| {
                                            ui.add_space(10.0);
                                            ui.label(
                                                RichText::new("No loaded sources reported yet")
                                                    .size(11.0)
                                                    .color(palette.muted),
                                            );
                                        });
                                    }
                                    for path in &session.loaded_sources {
                                        ui.horizontal(|ui| {
                                            ui.add_space(10.0);
                                            if ui
                                                .link(RichText::new(path.display().to_string()).size(11.0))
                                                .clicked()
                                            {
                                                actions.push(DebugAction::OpenSource(path.clone(), 1));
                                            }
                                        });
                                    }
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("Loaded sources appear once a session is running")
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                            }
                            DebugTab::Logs => {
                                let logs = debug
                                    .active()
                                    .map(|session| session.logs.clone())
                                    .unwrap_or_default();
                                if logs.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.add_space(10.0);
                                        ui.label(
                                            RichText::new("No adapter traffic yet")
                                                .size(11.0)
                                                .color(palette.muted),
                                        );
                                    });
                                }
                                egui::ScrollArea::vertical()
                                    .id_salt("debug-logs")
                                    .show(ui, |ui| {
                                        for line in logs.iter().rev() {
                                            ui.horizontal_wrapped(|ui| {
                                                ui.add_space(8.0);
                                                ui.label(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .size(10.5)
                                                        .color(palette.muted),
                                                );
                                            });
                                        }
                                    });
                            }
                        }

                        ui.add_space(8.0);
                        if !debug.sessions.is_empty() {
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(format!(
                                        "{} active session(s) · {} source, {} function breakpoint(s)",
                                        debug.sessions.iter().filter(|session| session.is_active()).count(),
                                        debug.breakpoints.source.len(),
                                        debug.breakpoints.function.len(),
                                    ))
                                    .size(10.5)
                                    .color(palette.muted),
                                );
                            });
                        }
                        ui.add_space(8.0);
                    });
                });
            });
        for action in actions {
            self.apply_debug_action(action);
        }
    }

    fn apply_debug_action(&mut self, action: DebugAction) {
        match action {
            DebugAction::StartConfig(index) => {
                if let Some(config) = self.debug.launch_configs.get(index).cloned() {
                    self.start_debug_configuration(config);
                }
            }
            DebugAction::HideSidebar => self.debug.sidebar_open = false,
            DebugAction::Continue => {
                if let Err(error) = self.debug.continue_() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::Pause => {
                if let Err(error) = self.debug.pause() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::Next => {
                if let Err(error) = self.debug.next() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::StepIn => {
                if let Err(error) = self.debug.step_in() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::StepOut => {
                if let Err(error) = self.debug.step_out() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::Restart => {
                if let Err(error) = self.debug.restart() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::Stop => {
                if let Err(error) = self.debug.stop() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugAction::SelectSession(id) => self.debug.select_session(id),
            DebugAction::CloseSession(id) => self.debug.close_session(id),
            DebugAction::SelectThread(id) => self.debug.select_thread(id),
            DebugAction::SelectFrame(id) => {
                self.debug.select_frame(id);
                if let Some(frame) = self.debug.selected_frame().cloned() {
                    self.debug_open_frame(&frame);
                }
            }
            DebugAction::ExpandVariable(reference) => self.debug.expand_variable(reference),
            DebugAction::SetNextStatement(frame_id) => {
                match self.debug.set_next_statement(frame_id) {
                    Ok(()) => self.status = "Jumped instruction pointer to selected statement".into(),
                    Err(error) => self.debug.feedback = Some(error),
                }
            }
            DebugAction::AddWatch => {
                let expression = self.debug_ui.watch_input.trim().to_string();
                if !expression.is_empty() {
                    self.debug.add_watch(&expression);
                    self.debug_ui.watch_input.clear();
                }
            }
            DebugAction::RemoveWatch(index) => self.debug.remove_watch(index),
            DebugAction::EvaluateConsole => {
                let expression = self.debug_ui.console_input.trim().to_string();
                if !expression.is_empty() {
                    self.debug.evaluate_console(&expression);
                    self.debug_ui.console_input.clear();
                }
            }
            DebugAction::ToggleBreakpointAtCursor => self.debug_toggle_breakpoint_at_cursor(),
            DebugAction::EditBreakpoint(original) => {
                self.debug_ui.editing_breakpoint = Some(BreakpointEditor {
                    condition: original.condition.clone().unwrap_or_default(),
                    hit_condition: original.hit_condition.clone().unwrap_or_default(),
                    log_message: original.log_message.clone().unwrap_or_default(),
                    original,
                });
            }
            DebugAction::ToggleBreakpointEnabled(original) => {
                let mut updated = original.clone();
                updated.enabled = !updated.enabled;
                updated.verified = false;
                updated.adapter_message = None;
                self.debug.set_breakpoint(&original, updated);
            }
            DebugAction::RemoveBreakpoint(path, line) => {
                self.debug.remove_breakpoint(&path, line);
            }
            DebugAction::ClearBreakpoints => self.debug.clear_breakpoints(),
            DebugAction::AddFunction => {
                let name = self.debug_ui.new_function.trim().to_string();
                if !name.is_empty() {
                    if self.debug.add_function_breakpoint(&name) {
                        self.debug_ui.new_function.clear();
                    } else {
                        self.debug.feedback = Some(format!("Function breakpoint '{name}' already exists"));
                    }
                }
            }
            DebugAction::RemoveFunction(name) => {
                self.debug.remove_function_breakpoint(&name);
            }
            DebugAction::ToggleExceptionFilter(id, enabled) => {
                self.debug.toggle_exception_filter(&id, enabled);
            }
            DebugAction::RequestSources => self.debug.request_loaded_sources(),
            DebugAction::OpenSource(path, line) => {
                let _ = self.open_problem_location(path, line.saturating_sub(1) as u32, 0);
            }
            DebugAction::RefreshDiscoveries => {
                self.debug.refresh_discoveries();
                self.debug.feedback = Some(format!(
                    "Refreshed {} adapter discovery result(s)",
                    self.debug.discoveries.len()
                ));
            }
        }
    }

    pub(super) fn show_debug_windows(&mut self, ctx: &egui::Context) {
        if self.debug.pending_safety.is_some() {
            let config = self.debug.pending_safety.clone().unwrap();
            let palette = self.palette;
            let mut confirm = false;
            let mut cancel = false;
            egui::Window::new("Confirm debug launch")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.heading("Confirm debug session");
                    ui.label(format!(
                        "'{}' will {} using {}.",
                        config.name,
                        config.request_name(),
                        config.adapter_id()
                    ));
                    if let Some(program) = config.program.as_deref() {
                        ui.label(format!("Program: {program}"));
                    }
                    if let Some(module) = config.module.as_deref() {
                        ui.label(format!("Module: {module}"));
                    }
                    if let Some(pid) = config.attach_pid {
                        ui.label(format!("Attach PID: {pid}"));
                    }
                    if config.privileged {
                        ui.label(
                            RichText::new("This configuration requests privileged launch arguments.")
                                .color(palette.warning),
                        );
                    }
                    if config.request == crate::debug::DebugRequestKind::Attach {
                        ui.label(
                            RichText::new("Attaching to a running process can pause or alter it.")
                                .color(palette.warning),
                        );
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Start debug session").clicked() {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirm {
                let result = self.debug.confirm_pending_safety();
                self.apply_debug_start(result);
            } else if cancel || ctx.input(|input| input.key_pressed(Key::Escape)) {
                self.debug.cancel_pending_safety();
            }
        }

        if let Some(discovery) = self.debug.pending_install.clone() {
            let palette = self.palette;
            let command = self.debug.managed_install_command(&discovery.adapter_id);
            let mut run_install = false;
            let mut copy = false;
            let mut close = false;
            egui::Window::new("Debug adapter required")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.heading(format!("{} is not installed", discovery.label));
                    if let Some(error) = discovery.error.as_deref() {
                        ui.label(RichText::new(error).color(palette.warning));
                    }
                    if let Some(hint) = discovery.install_hint.as_deref() {
                        ui.label(hint);
                    }
                    if let Some(command) = command.as_deref() {
                        ui.label(RichText::new("Managed install command").strong());
                        ui.add(
                            egui::Label::new(RichText::new(command).monospace().color(palette.accent))
                                .wrap(),
                        );
                        ui.horizontal(|ui| {
                            if ui.button("Run install in terminal").clicked() {
                                run_install = true;
                            }
                            if ui.button("Copy command").clicked() {
                                copy = true;
                            }
                        });
                    }
                    ui.label(
                        RichText::new(format!("Searched: {}", discovery.searched.join(", ")))
                            .size(10.5)
                            .color(palette.muted),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
            if copy {
                if let Some(command) = command.as_deref() {
                    ctx.copy_text(command.to_owned());
                    self.status = "Copied debug adapter install command".to_owned();
                }
            }
            if run_install {
                if let Some(command) = command.as_deref() {
                    if self.ensure_workspace_trusted("debug adapter installation") {
                        if let Some(root) = self.workspace.root().map(Path::to_path_buf) {
                            match self.terminal.run_in_new_session(&root, command) {
                                Ok(()) => {
                                    self.status = format!("Installing debug adapter: {command}");
                                    self.debug.pending_install = None;
                                }
                                Err(error) => {
                                    self.debug.feedback = Some(format!("Could not start install: {error}"));
                                }
                            }
                        } else {
                            self.debug.feedback = Some("Open a workspace folder to run the installer".into());
                        }
                    }
                }
            } else if close || ctx.input(|input| input.key_pressed(Key::Escape)) {
                self.debug.pending_install = None;
            }
        }

        if let Some(mut editor) = self.debug_ui.editing_breakpoint.take() {
            let palette = self.palette;
            let mut save = false;
            let mut cancel = false;
            let mut visible = true;
            let file = editor
                .original
                .path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| editor.original.path.display().to_string());
            egui::Window::new("Breakpoint options")
                .open(&mut visible)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!("{}:{}", file, editor.original.line))
                            .monospace()
                            .color(palette.accent),
                    );
                    ui.label("Condition");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.condition)
                            .hint_text("e.g. x > 4")
                            .desired_width(320.0),
                    );
                    ui.label("Hit count condition");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.hit_condition)
                            .hint_text("e.g. >= 3")
                            .desired_width(320.0),
                    );
                    ui.label("Log message (logpoint)");
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.log_message)
                            .hint_text("e.g. value is {x}")
                            .desired_width(320.0),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Save breakpoint").clicked() {
                            save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                let trim_opt = |text: &str| {
                    let trimmed = text.trim();
                    (!trimmed.is_empty()).then(|| trimmed.to_string())
                };
                let updated = SourceBreakpoint {
                    path: editor.original.path.clone(),
                    line: editor.original.line,
                    condition: trim_opt(&editor.condition),
                    hit_condition: trim_opt(&editor.hit_condition),
                    log_message: trim_opt(&editor.log_message),
                    enabled: editor.original.enabled,
                    verified: false,
                    adapter_message: None,
                };
                self.debug.set_breakpoint(&editor.original, updated);
                self.status = format!("Updated breakpoint at {}:{}", file, editor.original.line);
            } else if cancel || !visible || ctx.input(|input| input.key_pressed(Key::Escape)) {
                // Editor dismissed.
            } else {
                self.debug_ui.editing_breakpoint = Some(editor);
            }
        }

        if let Some(mut editor) = self.debug_ui.variable_edit.take() {
            let palette = self.palette;
            let mut apply = false;
            let mut cancel = false;
            let mut visible = true;
            egui::Window::new("Set variable")
                .open(&mut visible)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(&editor.name)
                            .monospace()
                            .color(palette.accent),
                    );
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut editor.value).desired_width(280.0),
                    );
                    if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                        apply = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Set value").clicked() {
                            apply = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply {
                match self
                    .debug
                    .edit_variable(editor.reference, &editor.name, &editor.value)
                {
                    Ok(()) => self.status = format!("Setting {} = {}", editor.name, editor.value),
                    Err(error) => self.debug.feedback = Some(error),
                }
            } else if !cancel && visible && !ctx.input(|input| input.key_pressed(Key::Escape)) {
                self.debug_ui.variable_edit = Some(editor);
            }
        }
    }

    fn apply_debug_start(&mut self, result: Result<Option<u64>, String>) {
        match result {
            Ok(Some(_)) => {
                if let Some(feedback) = self.debug.feedback.clone() {
                    self.status = feedback;
                }
            }
            Ok(None) => {
                if let Some(feedback) = self.debug.feedback.clone() {
                    self.status = feedback;
                }
            }
            Err(error) => {
                self.debug.feedback = Some(error.clone());
                self.status = format!("Debug: {error}");
            }
        }
    }

    fn resolve_extension_debug_configuration(
        &mut self,
        config: LaunchConfiguration,
    ) -> Option<LaunchConfiguration> {
        match self.extensions.resolve_js_debug_configuration(&config) {
            Ok(Some(config)) => Some(config),
            Ok(None) => {
                let message = "Debug configuration was cancelled by the extension".to_owned();
                self.debug.feedback = Some(message.clone());
                self.status = format!("Debug: {message}");
                None
            }
            Err(error) => {
                self.debug.feedback = Some(error.clone());
                self.status = format!("Debug: {error}");
                None
            }
        }
    }

    fn apply_extension_debug_adapter(&mut self, config: &LaunchConfiguration) -> bool {
        let trusted = self.workspace_trusted();
        match self.extensions.resolve_js_debug_adapter(config, trusted) {
            Some(Ok(discovery)) => {
                self.debug.set_start_discovery_override(Some(discovery));
                true
            }
            Some(Err(error)) => {
                self.debug.set_start_discovery_override(None);
                self.debug.feedback = Some(error.clone());
                self.status = format!("Debug: {error}");
                false
            }
            None => {
                self.debug.set_start_discovery_override(None);
                true
            }
        }
    }

    pub(super) fn start_debug_configuration(&mut self, config: LaunchConfiguration) {
        if !self.ensure_workspace_trusted("project tasks and debug commands") {
            return;
        }
        let Some(config) = self.resolve_extension_debug_configuration(config) else {
            return;
        };
        if !self.apply_extension_debug_adapter(&config) {
            return;
        }
        let active_file = self.file.clone();
        self.debug.set_active_file(active_file.as_deref());
        let result = self.debug.request_start(&config);
        self.apply_debug_start(result);
    }

    pub(super) fn debug_start_selected_config(&mut self) {
        if !self.ensure_workspace_trusted("project tasks and debug commands") {
            return;
        }
        if let Some(config) = self
            .debug
            .launch_configs
            .get(self.debug_ui.selected_config.min(self.debug.launch_configs.len().saturating_sub(1)))
            .cloned()
        {
            let Some(config) = self.resolve_extension_debug_configuration(config) else {
                return;
            };
            if !self.apply_extension_debug_adapter(&config) {
                return;
            }
            let active_file = self.file.clone();
            self.debug.set_active_file(active_file.as_deref());
            let result = self.debug.request_start(&config);
            self.apply_debug_start(result);
        } else {
            let message = "No debug launch configuration is available for this workspace".to_owned();
            self.debug.feedback = Some(message.clone());
            self.status = message;
        }
    }

    pub(super) fn debug_start_or_continue(&mut self) {
        if !self.ensure_workspace_trusted("project tasks and debug commands") {
            return;
        }
        match self.debug.active_state() {
            DebugState::Stopped => {
                if let Err(error) = self.debug.continue_() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugState::Running | DebugState::Starting => {
                if let Err(error) = self.debug.pause() {
                    self.debug.feedback = Some(error);
                }
            }
            DebugState::Terminated | DebugState::Error => self.debug_start_selected_config(),
        }
    }

    fn debug_command_result(&mut self, result: Result<(), String>) {
        if let Err(error) = result {
            self.debug.feedback = Some(error.clone());
            self.status = format!("Debug: {error}");
        }
    }

    pub(super) fn debug_toggle_sidebar(&mut self) {
        self.debug.sidebar_open = !self.debug.sidebar_open;
    }

    pub(super) fn debug_open_breakpoints(&mut self) {
        self.debug.sidebar_open = true;
        self.debug_ui.tab = DebugTab::Breakpoints;
    }

    pub(super) fn debug_pause_session(&mut self) {
        let result = self.debug.pause();
        self.debug_command_result(result);
    }

    pub(super) fn debug_stop_session(&mut self) {
        let result = self.debug.stop();
        self.debug_command_result(result);
    }

    pub(super) fn debug_restart_session(&mut self) {
        let result = self.debug.restart();
        self.debug_command_result(result);
    }

    pub(super) fn debug_step_over(&mut self) {
        let result = self.debug.next();
        self.debug_command_result(result);
    }

    pub(super) fn debug_step_into(&mut self) {
        let result = self.debug.step_in();
        self.debug_command_result(result);
    }

    pub(super) fn debug_step_out(&mut self) {
        let result = self.debug.step_out();
        self.debug_command_result(result);
    }

    pub(super) fn debug_toggle_breakpoint_at_cursor(&mut self) {
        let Some(path) = self.file.clone() else {
            self.status = "Open a file to set a breakpoint".to_owned();
            return;
        };
        let line = self.row + 1;
        self.debug_toggle_breakpoint_at_line(&path, line, false);
    }

    pub(super) fn debug_toggle_breakpoint_at_line(&mut self, path: &Path, line: usize, edit: bool) {
        if edit {
            self.debug_edit_breakpoint_at_line(path, line);
            return;
        }
        let added = self.debug.toggle_breakpoint(path, line);
        self.status = format!(
            "{} breakpoint at {}:{}",
            if added { "Added" } else { "Removed" },
            path.display(),
            line
        );
    }

    pub(super) fn debug_edit_breakpoint_at_cursor(&mut self) {
        let Some(path) = self.file.clone() else {
            self.status = "Open a file to edit breakpoints".to_owned();
            return;
        };
        let line = self.row + 1;
        self.debug_edit_breakpoint_at_line(&path, line);
    }

    pub(super) fn debug_edit_breakpoint_at_line(&mut self, path: &Path, line: usize) {
        if let Some(existing) = self
            .debug
            .breakpoints
            .source
            .iter()
            .find(|breakpoint| crate::debug::same_path(&breakpoint.path, path) && breakpoint.line == line)
            .cloned()
        {
            self.debug_ui.editing_breakpoint = Some(BreakpointEditor {
                condition: existing.condition.clone().unwrap_or_default(),
                hit_condition: existing.hit_condition.clone().unwrap_or_default(),
                log_message: existing.log_message.clone().unwrap_or_default(),
                original: existing,
            });
        } else {
            self.debug.toggle_breakpoint(path, line);
            if let Some(added) = self
                .debug
                .breakpoints
                .source
                .iter()
                .find(|breakpoint| crate::debug::same_path(&breakpoint.path, path) && breakpoint.line == line)
                .cloned()
            {
                self.debug_ui.editing_breakpoint = Some(BreakpointEditor {
                    condition: String::new(),
                    hit_condition: String::new(),
                    log_message: String::new(),
                    original: added,
                });
            }
        }
    }

    pub(super) fn debug_run_to_cursor(&mut self) {
        let Some(path) = self.file.clone() else {
            return;
        };
        let line = self.row + 1;
        if let Err(error) = self.debug.run_to_cursor(&path, line) {
            self.debug.feedback = Some(error.clone());
            self.status = format!("Debug: {error}");
        }
    }

    pub(super) fn debug_open_frame(&mut self, frame: &StackFrameInfo) {
        if let Some(path) = frame.source.as_ref() {
            let _ = self.open_problem_location(
                path.clone(),
                frame.line.saturating_sub(1) as u32,
                frame.column.saturating_sub(1) as u32,
            );
        }
    }

    pub(super) fn debug_reveal_selected_frame(&mut self) {
        if let Some(frame) = self.debug.selected_frame().cloned() {
            self.debug_open_frame(&frame);
        }
    }

    pub(super) fn debug_update_hover(
        &mut self,
        target: Option<CursorPosition>,
        started_at: Option<f64>,
        time: f64,
    ) {
        if self.debug_ui.hover_target != target {
            self.debug_ui.hover_target = target;
            self.debug_ui.hover_key = None;
            self.debug.clear_hover();
            self.lsp.clear_hover();
        }
        let Some(target) = target else {
            return;
        };
        if !self.debug.is_paused() || self.mouse_hover_suppressed_until_pointer_moves {
            return;
        }
        if !started_at.is_some_and(|started| time - started >= 0.45) {
            return;
        }
        let Some(line) = self.lines.get(target.row) else {
            return;
        };
        let Some(word) = word_at_cursor(line, target.col) else {
            return;
        };
        let key = (target.row, target.col, word.clone());
        if self.debug_ui.hover_key.as_ref() == Some(&key) {
            return;
        }
        self.debug_ui.hover_key = Some(key);
        if self.debug.evaluate_hover(&word).is_err() {
            self.debug_ui.hover_key = None;
        }
    }
}

fn render_watch(
    ui: &mut egui::Ui,
    watch: &WatchValue,
    index: usize,
    palette: Palette,
    actions: &mut Vec<DebugAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        let value = if watch.loading {
            "evaluating..."
        } else if let Some(error) = watch.error.as_deref() {
            error
        } else {
            watch.value.as_str()
        };
        let color = if watch.error.is_some() {
            palette.error
        } else {
            palette.text
        };
        let mut label = format!("{} = {}", watch.expression, value);
        if let Some(type_name) = watch.type_name.as_deref() {
            label.push_str(&format!("  ({type_name})"));
        }
        ui.label(RichText::new(label).monospace().size(11.0).color(color));
        if ui.small_button("Remove").clicked() {
            actions.push(DebugAction::RemoveWatch(index));
        }
    });
}

fn render_breakpoint_row(
    ui: &mut egui::Ui,
    breakpoint: &SourceBreakpoint,
    palette: Palette,
    actions: &mut Vec<DebugAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        let mark = if !breakpoint.enabled {
            "○"
        } else if breakpoint.is_logpoint() {
            "◆"
        } else if breakpoint.verified {
            "●"
        } else {
            "◌"
        };
        let color = if !breakpoint.enabled {
            palette.muted
        } else if breakpoint.is_logpoint() {
            palette.accent
        } else if breakpoint.verified {
            palette.error
        } else {
            palette.warning
        };
        ui.label(RichText::new(mark).size(11.5).color(color));
        let file = breakpoint
            .path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| breakpoint.path.display().to_string());
        let mut text = format!("{file}:{}", breakpoint.line);
        if breakpoint.is_conditional() {
            text.push_str(&format!(" if {}", breakpoint.condition.as_deref().unwrap_or_default()));
        }
        if breakpoint.is_hit_count() {
            text.push_str(&format!(" hits {}", breakpoint.hit_condition.as_deref().unwrap_or_default()));
        }
        if let Some(log) = breakpoint.log_message.as_deref().filter(|log| !log.trim().is_empty()) {
            text.push_str(&format!(" log: {log}"));
        }
        ui.label(RichText::new(text).monospace().size(11.0).color(palette.text));
        if ui.small_button("edit").clicked() {
            actions.push(DebugAction::EditBreakpoint(breakpoint.clone()));
        }
        if ui
            .small_button(if breakpoint.enabled { "disable" } else { "enable" })
            .clicked()
        {
            actions.push(DebugAction::ToggleBreakpointEnabled(breakpoint.clone()));
        }
        if ui.small_button("remove").clicked() {
            actions.push(DebugAction::RemoveBreakpoint(
                breakpoint.path.clone(),
                breakpoint.line,
            ));
        }
    });
    if let Some(message) = breakpoint.adapter_message.as_deref().filter(|message| !message.trim().is_empty()) {
        ui.horizontal(|ui| {
            ui.add_space(28.0);
            ui.label(RichText::new(message).size(10.5).color(palette.muted));
        });
    }
}

fn word_at_cursor(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == ':' || ch == '-' || ch == '>';
    let start = col.min(chars.len().saturating_sub(1));
    if !is_word(chars[start]) {
        if start > 0 && is_word(chars[start - 1]) {
            // allow cursor right after identifier
        } else {
            return None;
        }
    }
    let mut left = start.min(chars.len() - 1);
    while left > 0 && is_word(chars[left - 1]) {
        left -= 1;
    }
    let mut right = start.min(chars.len() - 1);
    while right + 1 < chars.len() && is_word(chars[right + 1]) {
        right += 1;
    }
    while right >= left && matches!(chars[right], '.' | ':' | '-' | '>') {
        if right == 0 {
            break;
        }
        right -= 1;
    }
    while left <= right && matches!(chars[left], '.' | ':' | '-' | '>') {
        left += 1;
    }
    if left > right {
        return None;
    }
    let word: String = chars[left..=right].iter().collect();
    let trimmed = word.trim_matches(|ch: char| ch == '.' || ch == ':' || ch == '-' || ch == '>');
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}
