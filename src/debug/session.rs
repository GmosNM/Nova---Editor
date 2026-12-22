use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender},
    time::Instant,
};

use serde_json::{Value, json};

use super::{
    breakpoints::{
        BreakpointState, PathMapping, map_local_path, map_remote_path, same_path,
    },
    config::{AdapterDiscovery, LaunchConfiguration},
    protocol::{DapClient, DapIncoming},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugState {
    Starting,
    Running,
    Stopped,
    Terminated,
    Error,
}

impl DebugState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Starting => "Starting",
            Self::Running => "Running",
            Self::Stopped => "Stopped",
            Self::Terminated => "Terminated",
            Self::Error => "Crashed",
        }
    }

    pub fn active(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopped)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugCapabilities {
    pub configuration_done: bool,
    pub function_breakpoints: bool,
    pub conditional_breakpoints: bool,
    pub hit_conditional_breakpoints: bool,
    pub log_points: bool,
    pub exception_filters: Vec<(String, String)>,
    pub set_variable: bool,
    pub loaded_sources: bool,
    pub restart: bool,
    pub cancel: bool,
    pub evaluate_for_hover: bool,
    pub goto_targets: bool,
}

impl DebugCapabilities {
    fn from_json(body: &Value) -> Self {
        let flag = |name: &str| body.get(name).and_then(Value::as_bool).unwrap_or(false);
        let exception_filters = body
            .get("exceptionBreakpointFilters")
            .and_then(Value::as_array)
            .map(|filters| {
                filters
                    .iter()
                    .filter_map(|filter| {
                        let id = filter.get("filter").and_then(Value::as_str)?.to_string();
                        let label = filter
                            .get("label")
                            .and_then(Value::as_str)
                            .unwrap_or(&id)
                            .to_string();
                        Some((id, label))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            configuration_done: flag("supportsConfigurationDoneRequest"),
            function_breakpoints: flag("supportsFunctionBreakpoints"),
            conditional_breakpoints: flag("supportsConditionalBreakpoints"),
            hit_conditional_breakpoints: flag("supportsHitConditionalBreakpoints"),
            log_points: flag("supportsLogPoints"),
            exception_filters,
            set_variable: flag("supportsSetVariable"),
            loaded_sources: flag("supportsLoadedSourcesRequest"),
            restart: flag("supportsRestartRequest"),
            cancel: flag("supportsCancelRequest"),
            evaluate_for_hover: flag("supportsEvaluateForHover"),
            goto_targets: flag("supportsGotoTargetsRequest"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackFrameInfo {
    pub id: i64,
    pub name: String,
    pub source: Option<PathBuf>,
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopeInfo {
    pub name: String,
    pub variables_reference: i64,
    pub expensive: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariableInfo {
    pub name: String,
    pub value: String,
    pub type_name: Option<String>,
    pub variables_reference: i64,
    pub evaluate_name: Option<String>,
    pub named_variables: Option<usize>,
    pub indexed_variables: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchValue {
    pub expression: String,
    pub value: String,
    pub type_name: Option<String>,
    pub variables_reference: i64,
    pub error: Option<String>,
    pub loading: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleLevel {
    Input,
    Output,
    Error,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEntry {
    pub level: ConsoleLevel,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverInfo {
    pub expression: String,
    pub result: String,
    pub type_name: Option<String>,
    pub variables_reference: i64,
    pub frame_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakpointUpdate {
    pub path: PathBuf,
    pub line: usize,
    pub verified: bool,
    pub message: Option<String>,
}

#[derive(Clone, Debug)]
struct AdapterSpawn {
    program: PathBuf,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    env: HashMap<String, String>,
    server: Option<(String, u16)>,
    named_pipe: Option<String>,
}

#[derive(Clone, Debug)]
enum EvalTarget {
    Watch(usize),
    Hover(String),
    Console,
}

#[derive(Clone, Debug)]
enum PendingKind {
    Initialize,
    Launch,
    ConfigurationDone,
    SetBreakpoints(PathBuf),
    SetFunctionBreakpoints,
    SetExceptionBreakpoints,
    Threads,
    StackTrace,
    Scopes,
    Variables { reference: i64, root: bool },
    Evaluate(EvalTarget),
    SetVariable { reference: i64, name: String },
    SetNextStatement,
    LoadedSources,
    Continue,
    Pause,
    Next,
    StepIn,
    StepOut,
}

pub struct DebugSession {
    pub id: u64,
    pub name: String,
    pub config: LaunchConfiguration,
    pub state: DebugState,
    pub capabilities: DebugCapabilities,
    pub threads: Vec<ThreadInfo>,
    pub selected_thread: Option<i64>,
    pub frames: Vec<StackFrameInfo>,
    pub selected_frame: Option<i64>,
    pub scopes: Vec<ScopeInfo>,
    pub variables: BTreeMap<i64, Vec<VariableInfo>>,
    pub loaded_scopes: HashSet<i64>,
    pub watches: Vec<String>,
    pub watch_values: Vec<WatchValue>,
    pub console: Vec<ConsoleEntry>,
    pub hover: Option<HoverInfo>,
    pub loaded_sources: Vec<PathBuf>,
    pub logs: Vec<String>,
    pub error: Option<String>,
    pub stop_reason: Option<String>,
    pub hit_breakpoint_ids: Vec<i64>,
    pub(crate) breakpoints: BreakpointState,
    root: Option<PathBuf>,
    launch_file: Option<PathBuf>,
    path_mappings: Vec<PathMapping>,
    temp_breakpoint: Option<(PathBuf, usize)>,
    requested_variables: HashSet<i64>,
    pending: HashMap<i64, PendingKind>,
    breakpoint_updates: Vec<BreakpointUpdate>,
    initialized_event: bool,
    configuration_sent: bool,
    launch_sent: bool,
    client: DapClient,
    spawn: Option<AdapterSpawn>,
    in_memory_restart: bool,
    inline_extension: Option<String>,
    inline_out: Option<Receiver<Value>>,
    inline_in: Option<Sender<Result<Value, String>>>,
}

impl DebugSession {
    pub fn start(
        id: u64,
        config: LaunchConfiguration,
        discovery: &AdapterDiscovery,
        breakpoints: &BreakpointState,
        cwd: Option<&Path>,
        launch_file: Option<&Path>,
    ) -> Result<Self, String> {
        let (client, spawn, inline) = if let Some(extension_id) = &discovery.inline {
            let (client, out_rx, in_tx) = DapClient::inline_pair();
            (client, None, Some((extension_id.clone(), out_rx, in_tx)))
        } else if let Some((host, port)) = &discovery.server {
            let client = DapClient::connect(host, *port)?;
            let spawn = AdapterSpawn {
                program: PathBuf::new(),
                args: Vec::new(),
                cwd: None,
                env: HashMap::new(),
                server: Some((host.clone(), *port)),
                named_pipe: None,
            };
            (client, Some(spawn), None)
        } else if let Some(path) = &discovery.named_pipe {
            let client = DapClient::connect_named_pipe(path)?;
            let spawn = AdapterSpawn {
                program: PathBuf::new(),
                args: Vec::new(),
                cwd: None,
                env: HashMap::new(),
                server: None,
                named_pipe: Some(path.clone()),
            };
            (client, Some(spawn), None)
        } else {
            let program = discovery
                .program
                .clone()
                .ok_or_else(|| discovery.error.clone().unwrap_or_else(|| "Debug adapter not available".into()))?;
            let spawn = AdapterSpawn {
                program,
                args: discovery.args.clone(),
                cwd: cwd.map(Path::to_path_buf),
                env: discovery.env.iter().map(|(key, value)| (key.clone(), value.clone())).collect(),
                server: None,
                named_pipe: None,
            };
            let client = DapClient::spawn(&spawn.program, &spawn.args, spawn.cwd.as_deref(), &spawn.env)?;
            (client, Some(spawn), None)
        };
        let mut session = Self::new(
            id,
            config,
            breakpoints,
            client,
            spawn,
            false,
            cwd.map(Path::to_path_buf),
            launch_file.map(Path::to_path_buf),
        );
        if let Some((extension_id, out_rx, in_tx)) = inline {
            session.inline_extension = Some(extension_id);
            session.inline_out = Some(out_rx);
            session.inline_in = Some(in_tx);
        }
        session.send_initialize();
        Ok(session)
    }

    #[cfg(test)]
    pub fn in_memory(
        id: u64,
        config: LaunchConfiguration,
        breakpoints: &BreakpointState,
    ) -> (Self, std::sync::mpsc::Receiver<Value>, std::sync::mpsc::Sender<Result<Value, String>>) {
        let (client, outbound, inbound) = DapClient::in_memory();
        let mut session = Self::new(id, config, breakpoints, client, None, true, None, None);
        session.send_initialize();
        (session, outbound, inbound)
    }

    fn new(
        id: u64,
        config: LaunchConfiguration,
        breakpoints: &BreakpointState,
        client: DapClient,
        spawn: Option<AdapterSpawn>,
        in_memory_restart: bool,
        root: Option<PathBuf>,
        launch_file: Option<PathBuf>,
    ) -> Self {
        let name = if config.name.trim().is_empty() {
            format!("Session {id}")
        } else {
            config.name.clone()
        };
        let path_mappings = config.source_maps.clone();
        Self {
            id,
            name,
            config,
            state: DebugState::Starting,
            capabilities: DebugCapabilities::default(),
            threads: Vec::new(),
            selected_thread: None,
            frames: Vec::new(),
            selected_frame: None,
            scopes: Vec::new(),
            variables: BTreeMap::new(),
            loaded_scopes: HashSet::new(),
            watches: Vec::new(),
            watch_values: Vec::new(),
            console: Vec::new(),
            hover: None,
            loaded_sources: Vec::new(),
            logs: Vec::new(),
            error: None,
            stop_reason: None,
            hit_breakpoint_ids: Vec::new(),
            breakpoints: breakpoints.clone(),
            path_mappings,
            root,
            launch_file,
            temp_breakpoint: None,
            requested_variables: HashSet::new(),
            pending: HashMap::new(),
            breakpoint_updates: Vec::new(),
            initialized_event: false,
            configuration_sent: false,
            launch_sent: false,
            client,
            spawn,
            in_memory_restart,
            inline_extension: None,
            inline_out: None,
            inline_in: None,
        }
    }

    pub fn inline_extension(&self) -> Option<&str> {
        self.inline_extension.as_deref()
    }

    pub fn drain_inline_outbound(&mut self) -> Vec<Value> {
        let mut messages = Vec::new();
        if let Some(receiver) = &self.inline_out {
            while let Ok(message) = receiver.try_recv() {
                messages.push(message);
            }
        }
        messages
    }

    pub fn deliver_inline_message(&mut self, result: Result<Value, String>) -> bool {
        let Some(sender) = &self.inline_in else {
            return false;
        };
        sender.send(result).is_ok()
    }

    pub fn is_active(&self) -> bool {
        self.state.active()
    }

    pub fn has_pending_requests(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn take_breakpoint_updates(&mut self) -> Vec<BreakpointUpdate> {
        std::mem::take(&mut self.breakpoint_updates)
    }

    fn send_initialize(&mut self) {
        let arguments = json!({
            "clientID": "nova",
            "clientName": "Nova",
            "adapterID": self.config.adapter_id(),
            "pathFormat": "path",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "supportsVariableType": true,
            "supportsVariablePaging": false,
            "supportsRunInTerminalRequest": false,
            "supportsProgressReporting": false,
            "supportsInvalidatedEvent": false,
            "supportsMemoryReferences": false,
            "supportsStartDebuggingRequest": false,
        });
        if let Some(seq) = self.client.request("initialize", Some(arguments)) {
            self.pending.insert(seq, PendingKind::Initialize);
        } else {
            self.fail("Failed to send initialize request");
        }
    }

    fn request(&mut self, command: &str, arguments: Option<Value>, kind: PendingKind) {
        if let Some(seq) = self.client.request(command, arguments) {
            self.pending.insert(seq, kind);
        } else {
            self.fail(&format!("Failed to send {command} request"));
        }
    }

    fn fail(&mut self, message: &str) {
        self.state = DebugState::Error;
        self.error = Some(message.to_string());
        self.console.push(ConsoleEntry {
            level: ConsoleLevel::Error,
            text: message.to_string(),
        });
    }

    fn log(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.logs.push(text.clone());
        self.console.push(ConsoleEntry {
            level: ConsoleLevel::Info,
            text,
        });
    }

    pub fn poll(&mut self, now: Instant) -> Vec<DapIncoming> {
        let incoming = self.client.poll(now);
        while let Ok(line) = self.client.logs.try_recv() {
            self.logs.push(line);
        }
        for event in &incoming {
            match event {
                DapIncoming::Response {
                    request_seq,
                    command,
                    success,
                    message,
                    body,
                } => {
                    let kind = self.pending.remove(request_seq);
                    self.handle_response(*request_seq, kind, command, *success, message.as_deref(), body);
                }
                DapIncoming::Timeout { request_seq, .. } => {
                    let kind = self.pending.remove(request_seq);
                    let command = kind
                        .as_ref()
                        .map(kind_command)
                        .unwrap_or("request");
                    self.handle_response(
                        *request_seq,
                        kind,
                        command,
                        false,
                        Some("Request timed out"),
                        &Value::Null,
                    );
                }
                DapIncoming::Event { event, body } => self.handle_event(event, body),
                DapIncoming::ReverseRequest { seq, command, .. } => {
                    self.client
                        .respond(*seq, command, false, Some("Unsupported request"), None);
                }
                DapIncoming::Error(message) => {
                    if self.state != DebugState::Terminated {
                        self.fail(message);
                    } else {
                        self.logs.push(message.clone());
                    }
                }
            }
        }
        incoming
    }

    fn handle_response(
        &mut self,
        _request_seq: i64,
        kind: Option<PendingKind>,
        command: &str,
        success: bool,
        message: Option<&str>,
        body: &Value,
    ) {
        let Some(kind) = kind else {
            return;
        };
        match &kind {
            PendingKind::Initialize => {
                if !success {
                    let error = format!("initialize failed: {}", message.unwrap_or("unknown error"));
                    self.fail(&error);
                    return;
                }
                self.capabilities = DebugCapabilities::from_json(body);
                let arguments = self.launch_arguments();
                self.launch_sent = true;
                self.request(self.config.request_name(), Some(arguments), PendingKind::Launch);
            }
            PendingKind::Launch => {
                if !success {
                    let error = format!("Launch failed: {}", message.unwrap_or("adapter rejected configuration"));
                    self.fail(&error);
                    return;
                }
                if self.initialized_event && !self.capabilities.configuration_done && self.state == DebugState::Starting {
                    self.state = DebugState::Running;
                }
            }
            PendingKind::ConfigurationDone => {
                if !success {
                    let error = format!("Configuration failed: {}", message.unwrap_or("unknown error"));
                    self.fail(&error);
                    return;
                }
                if self.state == DebugState::Starting {
                    self.state = DebugState::Running;
                }
            }
            PendingKind::SetBreakpoints(path) => {
                if success {
                    self.apply_source_breakpoint_response(path, body);
                } else {
                    self.log(format!(
                        "Breakpoints for {} were rejected: {}",
                        path.display(),
                        message.unwrap_or("unknown error")
                    ));
                }
            }
            PendingKind::SetFunctionBreakpoints => {
                if success {
                    let returned = body.get("breakpoints").and_then(Value::as_array).cloned().unwrap_or_default();
                    let enabled_names: Vec<String> = self
                        .breakpoints
                        .function
                        .iter()
                        .filter(|breakpoint| breakpoint.enabled)
                        .map(|breakpoint| breakpoint.name.clone())
                        .collect();
                    for (name, entry) in enabled_names.iter().zip(returned.iter()) {
                        if let Some(function) = self
                            .breakpoints
                            .function
                            .iter_mut()
                            .find(|breakpoint| &breakpoint.name == name)
                        {
                            function.verified = entry.get("verified").and_then(Value::as_bool).unwrap_or(false);
                        }
                    }
                }
            }
            PendingKind::SetExceptionBreakpoints => {
                if !success {
                    self.log(format!(
                        "Exception breakpoints were rejected: {}",
                        message.unwrap_or("unknown error")
                    ));
                }
            }
            PendingKind::Threads => {
                if success {
                    self.threads = body
                        .get("threads")
                        .and_then(Value::as_array)
                        .map(|threads| {
                            threads
                                .iter()
                                .filter_map(|thread| {
                                    Some(ThreadInfo {
                                        id: thread.get("id").and_then(Value::as_i64)?,
                                        name: thread
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("Thread")
                                            .to_string(),
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if self
                        .selected_thread
                        .is_none_or(|selected| !self.threads.iter().any(|thread| thread.id == selected))
                    {
                        self.selected_thread = self.threads.first().map(|thread| thread.id);
                    }
                    if self.state == DebugState::Stopped
                        && self.frames.is_empty()
                        && !self.pending.values().any(|kind| matches!(kind, PendingKind::StackTrace))
                    {
                        if let Some(thread_id) = self.selected_thread {
                            self.request_stack_trace(thread_id);
                        }
                    }
                } else {
                    self.log(format!("Could not list threads: {}", message.unwrap_or("unknown error")));
                }
            }
            PendingKind::StackTrace => {
                if success {
                    self.apply_stack_trace(body);
                } else {
                    self.log(format!("Could not read stack trace: {}", message.unwrap_or("unknown error")));
                }
            }
            PendingKind::Scopes => {
                if success {
                    self.scopes = body
                        .get("scopes")
                        .and_then(Value::as_array)
                        .map(|scopes| {
                            scopes
                                .iter()
                                .filter_map(|scope| {
                                    Some(ScopeInfo {
                                        name: scope
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("Scope")
                                            .to_string(),
                                        variables_reference: scope
                                            .get("variablesReference")
                                            .and_then(Value::as_i64)
                                            .unwrap_or(0),
                                        expensive: scope.get("expensive").and_then(Value::as_bool).unwrap_or(false),
                                    })
                                })
                                .filter(|scope| scope.variables_reference > 0)
                                .collect()
                        })
                        .unwrap_or_default();
                    let roots: Vec<i64> = self
                        .scopes
                        .iter()
                        .filter(|scope| !scope.expensive)
                        .map(|scope| scope.variables_reference)
                        .collect();
                    for reference in roots {
                        self.request_variables(reference, true);
                    }
                } else {
                    self.log(format!("Could not read scopes: {}", message.unwrap_or("unknown error")));
                }
            }
            PendingKind::Variables { reference, root } => {
                let reference = *reference;
                let root = *root;
                if success {
                    let variables = parse_variables(body.get("variables"));
                    self.variables.insert(reference, variables);
                    self.requested_variables.remove(&reference);
                    if root {
                        self.loaded_scopes.insert(reference);
                    }
                } else {
                    self.requested_variables.remove(&reference);
                    self.log(format!("Could not read variables: {}", message.unwrap_or("unknown error")));
                }
            }
            PendingKind::Evaluate(target) => match target.clone() {
                EvalTarget::Watch(index) => {
                    if let Some(entry) = self.watch_values.get_mut(index) {
                        entry.loading = false;
                        if success {
                            let result = body
                                .get("result")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let reference = body
                                .get("variablesReference")
                                .and_then(Value::as_i64)
                                .unwrap_or(0);
                            entry.value = result;
                            entry.type_name = body.get("type").and_then(Value::as_str).map(str::to_string);
                            entry.variables_reference = reference;
                            entry.error = None;
                        } else {
                            entry.error = Some(message.unwrap_or("evaluation failed").to_string());
                            entry.value = "<error>".into();
                        }
                    }
                }
                EvalTarget::Hover(expression) => {
                    if success {
                        let result = body
                            .get("result")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let frame_id = self.selected_frame;
                        let type_name = body.get("type").and_then(Value::as_str).map(str::to_string);
                        let variables_reference = body
                            .get("variablesReference")
                            .and_then(Value::as_i64)
                            .unwrap_or(0);
                        self.hover = Some(HoverInfo {
                            expression: expression.clone(),
                            result: if result.is_empty() { "<no value>".into() } else { result },
                            type_name,
                            variables_reference,
                            frame_id,
                        });
                    } else {
                        self.hover = Some(HoverInfo {
                            expression: expression.clone(),
                            result: format!("<{}>", message.unwrap_or("unavailable")),
                            type_name: None,
                            variables_reference: 0,
                            frame_id: self.selected_frame,
                        });
                    }
                }
                EvalTarget::Console => {
                    if success {
                        let result = body
                            .get("result")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        self.console.push(ConsoleEntry {
                            level: ConsoleLevel::Output,
                            text: if result.is_empty() { "<no result>".into() } else { result },
                        });
                    } else {
                        self.console.push(ConsoleEntry {
                            level: ConsoleLevel::Error,
                            text: format!(
                                "Evaluation failed: {}",
                                message.unwrap_or("adapter rejected expression")
                            ),
                        });
                    }
                }
            },
            PendingKind::SetVariable { reference, name } => {
                let reference = *reference;
                let name = name.clone();
                if success {
                    let value = body.get("value").and_then(Value::as_str).unwrap_or("").to_string();
                    let reference_out = body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
                    let type_name = body.get("type").and_then(Value::as_str).map(str::to_string);
                    if let Some(variable) = self
                        .variables
                        .get_mut(&reference)
                        .and_then(|variables| variables.iter_mut().find(|variable| variable.name == name))
                    {
                        variable.value = value;
                        variable.variables_reference = reference_out;
                        if type_name.is_some() {
                            variable.type_name = type_name;
                        }
                    }
                    self.log(format!("Set {name}"));
                } else {
                    self.log(format!(
                        "Could not set {name}: {}",
                        message.unwrap_or("adapter rejected the value")
                    ));
                }
            }
            PendingKind::SetNextStatement => {
                if success {
                    self.log("Jumped to the selected statement");
                } else {
                    self.log(format!(
                        "Could not set next statement: {}",
                        message.unwrap_or("adapter rejected the request")
                    ));
                }
            }
            PendingKind::LoadedSources => {
                if success {
                    if let Some(sources) = body.get("sources").and_then(Value::as_array) {
                        for source in sources {
                            let path = source
                                .get("path")
                                .and_then(Value::as_str)
                                .map(PathBuf::from)
                                .or_else(|| source.get("name").and_then(Value::as_str).map(PathBuf::from));
                            if let Some(path) = path {
                                let mapped = self.map_source_path(&path);
                                if !self.loaded_sources.iter().any(|existing| same_path(existing, &mapped)) {
                                    self.loaded_sources.push(mapped);
                                }
                            }
                        }
                    }
                } else {
                    self.log(format!(
                        "Could not load sources: {}",
                        message.unwrap_or("unknown error")
                    ));
                }
            }
            PendingKind::Continue | PendingKind::Next | PendingKind::StepIn | PendingKind::StepOut | PendingKind::Pause => {
                if !success {
                    self.log(format!(
                        "{command} failed: {}",
                        message.unwrap_or("adapter rejected the request")
                    ));
                } else if matches!(command, "continue" | "next" | "stepIn" | "stepOut")
                    && self.state == DebugState::Stopped
                {
                    self.state = DebugState::Running;
                    self.stop_reason = None;
                    self.hover = None;
                } else if command == "pause" {
                    self.log("pause acknowledged");
                }
            }
        }
    }

    fn launch_arguments(&self) -> Value {
        self.config
            .launch_arguments_with_file(self.root.as_deref(), self.launch_file.as_deref())
    }

    fn map_source_path(&self, path: &Path) -> PathBuf {
        map_remote_path(&self.path_mappings, path).unwrap_or_else(|| path.to_path_buf())
    }

    fn map_local_source_path(&self, path: &Path) -> PathBuf {
        map_local_path(&self.path_mappings, path)
    }

    fn apply_stack_trace(&mut self, body: &Value) {
        let frames: Vec<StackFrameInfo> = body
            .get("stackFrames")
            .and_then(Value::as_array)
            .map(|frames| {
                frames
                    .iter()
                    .enumerate()
                    .map(|(index, frame)| {
                        let source = frame
                            .get("source")
                            .and_then(|source| source.get("path").and_then(Value::as_str))
                            .map(|path| self.map_source_path(Path::new(path)));
                        StackFrameInfo {
                            id: frame.get("id").and_then(Value::as_i64).unwrap_or(index as i64),
                            name: frame
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("<unknown>")
                                .to_string(),
                            source,
                            line: frame.get("line").and_then(Value::as_u64).unwrap_or(1) as usize,
                            column: frame.get("column").and_then(Value::as_u64).unwrap_or(1) as usize,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.frames = frames;
        self.selected_frame = self.frames.first().map(|frame| frame.id);
        self.scopes.clear();
        self.variables.clear();
        self.loaded_scopes.clear();
        self.requested_variables.clear();
        self.hover = None;
        if let Some(frame_id) = self.selected_frame {
            self.request("scopes", Some(json!({ "frameId": frame_id })), PendingKind::Scopes);
        }
        self.refresh_watches();
    }

    fn apply_source_breakpoint_response(&mut self, path: &Path, body: &Value) {
        let Some(returned) = body.get("breakpoints").and_then(Value::as_array) else {
            return;
        };
        let mut index = 0;
        let lines: Vec<usize> = self
            .breakpoints
            .source
            .iter()
            .filter(|breakpoint| breakpoint.enabled && same_path(&breakpoint.path, path))
            .map(|breakpoint| breakpoint.line)
            .collect();
        for line in lines {
            let entry = returned.get(index);
            index += 1;
            let verified = entry
                .and_then(|entry| entry.get("verified"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let message = entry
                .and_then(|entry| entry.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if let Some(breakpoint) = self
                .breakpoints
                .source
                .iter_mut()
                .find(|breakpoint| same_path(&breakpoint.path, path) && breakpoint.line == line)
            {
                breakpoint.verified = verified;
                breakpoint.adapter_message = message.clone();
            }
            self.breakpoint_updates.push(BreakpointUpdate {
                path: path.to_path_buf(),
                line,
                verified,
                message,
            });
        }
    }

    fn handle_event(&mut self, event: &str, body: &Value) {
        match event {
            "initialized" => {
                self.initialized_event = true;
                self.send_configuration();
            }
            "stopped" => {
                self.state = DebugState::Stopped;
                self.stop_reason = body.get("reason").and_then(Value::as_str).map(str::to_string);
                self.hit_breakpoint_ids = body
                    .get("hitBreakpointIds")
                    .and_then(Value::as_array)
                    .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                if let Some(thread_id) = body.get("threadId").and_then(Value::as_i64) {
                    self.selected_thread = Some(thread_id);
                }
                self.frames.clear();
                self.selected_frame = None;
                self.scopes.clear();
                self.variables.clear();
                self.loaded_scopes.clear();
                self.requested_variables.clear();
                self.hover = None;
                self.request("threads", None, PendingKind::Threads);
                if let Some(thread_id) = self.selected_thread {
                    self.request_stack_trace(thread_id);
                }
            }
            "continued" => {
                self.state = DebugState::Running;
                self.stop_reason = None;
                self.hit_breakpoint_ids.clear();
                self.frames.clear();
                self.selected_frame = None;
                self.scopes.clear();
                self.variables.clear();
                self.loaded_scopes.clear();
                self.requested_variables.clear();
                self.hover = None;
                for watch in &mut self.watch_values {
                    watch.value = "<not available>".into();
                    watch.loading = false;
                }
            }
            "terminated" | "exited" => {
                self.state = DebugState::Terminated;
                self.stop_reason = None;
                self.hover = None;
                let code = body.get("exitCode").and_then(Value::as_i64);
                let text = match code {
                    Some(code) => format!("Debug session ended (exit code {code})"),
                    None => "Debug session ended".into(),
                };
                self.console.push(ConsoleEntry {
                    level: ConsoleLevel::Info,
                    text,
                });
            }
            "output" => {
                let text = body.get("output").and_then(Value::as_str).unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                let category = body.get("category").and_then(Value::as_str).unwrap_or("console");
                let text = strip_ansi(text);
                let level = match category {
                    "stderr" => ConsoleLevel::Error,
                    "stdout" => ConsoleLevel::Output,
                    _ => ConsoleLevel::Info,
                };
                self.console.push(ConsoleEntry { level, text });
            }
            "breakpoint" => {
                let before = self.breakpoints.clone();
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
                let path = self.map_source_path(&path);
                let line = breakpoint.get("line").and_then(Value::as_u64).unwrap_or(0) as usize;
                let verified = breakpoint
                    .get("verified")
                    .and_then(Value::as_bool)
                    .unwrap_or(reason == "changed");
                let message = breakpoint.get("message").and_then(Value::as_str).map(str::to_string);
                if let Some(entry) = self
                    .breakpoints
                    .source
                    .iter_mut()
                    .find(|entry| same_path(&entry.path, &path) && entry.line == line)
                {
                    entry.verified = verified;
                    entry.adapter_message = message.clone();
                }
                self.breakpoint_updates.push(BreakpointUpdate {
                    path,
                    line,
                    verified,
                    message,
                });
                let _ = before;
            }
            "loadedSource" => {
                if let Some(path) = body
                    .get("source")
                    .and_then(|source| source.get("path"))
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                {
                    let mapped = self.map_source_path(&path);
                    if !self.loaded_sources.iter().any(|existing| same_path(existing, &mapped)) {
                        self.loaded_sources.push(mapped);
                    }
                }
            }
            "thread" => {
                if body.get("reason").and_then(Value::as_str) == Some("started") {
                    self.request("threads", None, PendingKind::Threads);
                }
            }
            "capabilities" => {
                if let Some(caps) = body.get("capabilities") {
                    self.capabilities = DebugCapabilities::from_json(caps);
                }
            }
            _ => {}
        }
    }

    fn send_configuration(&mut self) {
        if self.configuration_sent {
            return;
        }
        self.configuration_sent = true;
        let paths = self.breakpoints.enabled_paths();
        let mut sent_paths: Vec<PathBuf> = paths.clone();
        if let Some((path, _)) = &self.temp_breakpoint {
            if !sent_paths.iter().any(|existing| same_path(existing, path)) {
                sent_paths.push(path.clone());
            }
        }
        for path in sent_paths {
            self.send_source_breakpoints(&path);
        }
        self.send_function_breakpoints();
        self.send_exception_breakpoints();
        if self.capabilities.configuration_done {
            self.request("configurationDone", None, PendingKind::ConfigurationDone);
        } else if self.state == DebugState::Starting && self.launch_sent {
            self.state = DebugState::Running;
        }
    }

    fn send_source_breakpoints(&mut self, path: &Path) {
        let mapped = self.map_local_source_path(path);
        let mut payload = self.breakpoints.dap_source_breakpoints(path);
        let mapped_text = mapped.to_string_lossy().to_string();
        let dap_path = mapped_text.strip_prefix(r"\\?\").unwrap_or(&mapped_text);
        payload["source"]["path"] = json!(dap_path);
        if let Some((temp_path, temp_line)) = &self.temp_breakpoint {
            if same_path(temp_path, path) {
                if let Some(breakpoints) = payload.get_mut("breakpoints").and_then(Value::as_array_mut) {
                    if !breakpoints.iter().any(|entry| entry.get("line").and_then(Value::as_u64) == Some(*temp_line as u64)) {
                        breakpoints.push(json!({ "line": temp_line }));
                    }
                    breakpoints.sort_by_key(|entry| entry.get("line").and_then(Value::as_u64).unwrap_or(0));
                }
            }
        }
        self.request("setBreakpoints", Some(payload), PendingKind::SetBreakpoints(path.to_path_buf()));
    }

    fn send_function_breakpoints(&mut self) {
        if !self.capabilities.function_breakpoints {
            return;
        }
        let payload = self.breakpoints.dap_function_breakpoints();
        self.request("setFunctionBreakpoints", Some(payload), PendingKind::SetFunctionBreakpoints);
    }

    fn send_exception_breakpoints(&mut self) {
        let payload = self.breakpoints.dap_exception_breakpoints();
        self.request("setExceptionBreakpoints", Some(payload), PendingKind::SetExceptionBreakpoints);
    }

    fn request_stack_trace(&mut self, thread_id: i64) {
        let arguments = json!({ "threadId": thread_id, "startFrame": 0, "levels": 64 });
        self.request("stackTrace", Some(arguments), PendingKind::StackTrace);
    }

    fn request_variables(&mut self, reference: i64, root: bool) {
        if reference <= 0 || self.requested_variables.contains(&reference) {
            return;
        }
        if !root && (self.loaded_scopes.contains(&reference) || self.variables.contains_key(&reference)) {
            return;
        }
        self.requested_variables.insert(reference);
        self.request(
            "variables",
            Some(json!({ "variablesReference": reference })),
            PendingKind::Variables { reference, root },
        );
    }

    fn refresh_watches(&mut self) {
        let count = self.watch_values.len();
        for index in 0..count {
            self.evaluate_watch(index);
        }
    }

    fn evaluate_watch(&mut self, index: usize) {
        let Some(expression) = self.watch_values.get(index).map(|watch| watch.expression.clone()) else {
            return;
        };
        if self.state != DebugState::Stopped {
            return;
        }
        if let Some(watch) = self.watch_values.get_mut(index) {
            watch.loading = true;
        }
        let mut arguments = json!({ "expression": expression, "context": "watch" });
        if let Some(frame_id) = self.selected_frame {
            arguments["frameId"] = json!(frame_id);
        }
        self.request("evaluate", Some(arguments), PendingKind::Evaluate(EvalTarget::Watch(index)));
    }

    pub fn add_watch(&mut self, expression: &str) {
        let expression = expression.trim();
        if expression.is_empty() {
            return;
        }
        self.watches.push(expression.to_string());
        self.watch_values.push(WatchValue {
            expression: expression.to_string(),
            value: "<not available>".into(),
            type_name: None,
            variables_reference: 0,
            error: None,
            loading: false,
        });
        let index = self.watch_values.len() - 1;
        self.evaluate_watch(index);
    }

    pub fn remove_watch(&mut self, index: usize) {
        if index < self.watches.len() {
            self.watches.remove(index);
            self.watch_values.remove(index);
        }
    }

    pub fn evaluate_console(&mut self, expression: &str) {
        let expression = expression.trim();
        if expression.is_empty() {
            return;
        }
        self.console.push(ConsoleEntry {
            level: ConsoleLevel::Input,
            text: format!("> {expression}"),
        });
        if self.state == DebugState::Terminated || self.state == DebugState::Error {
            self.console.push(ConsoleEntry {
                level: ConsoleLevel::Error,
                text: "No active debug session".into(),
            });
            return;
        }
        let mut arguments = json!({ "expression": expression, "context": "repl" });
        if let Some(frame_id) = self.selected_frame {
            arguments["frameId"] = json!(frame_id);
        }
        if let Some(seq) = self.client.request("evaluate", Some(arguments)) {
            self.pending.insert(seq, PendingKind::Evaluate(EvalTarget::Console));
        }
    }

    pub fn evaluate_hover(&mut self, expression: &str) -> Result<(), String> {
        let expression = expression.trim();
        if expression.is_empty() {
            return Err("Nothing to evaluate".into());
        }
        if self.state != DebugState::Stopped {
            return Err("Evaluation requires a stopped debug session".into());
        }
        let mut arguments = json!({ "expression": expression, "context": "hover" });
        if let Some(frame_id) = self.selected_frame {
            arguments["frameId"] = json!(frame_id);
        }
        let Some(seq) = self.client.request("evaluate", Some(arguments)) else {
            return Err("Debug session is closed".into());
        };
        self.pending
            .insert(seq, PendingKind::Evaluate(EvalTarget::Hover(expression.to_string())));
        Ok(())
    }

    pub fn clear_hover(&mut self) {
        self.hover = None;
    }

    pub fn expand_variable(&mut self, reference: i64) {
        if reference > 0 && !self.loaded_scopes.contains(&reference) && !self.variables.contains_key(&reference) {
            self.request_variables(reference, false);
        }
    }

    pub fn edit_variable(&mut self, reference: i64, name: &str, value: &str) -> Result<(), String> {
        if reference <= 0 || name.trim().is_empty() {
            return Err("No variable selected".into());
        }
        if self.state == DebugState::Terminated || self.state == DebugState::Error {
            return Err("Debug session is not active".into());
        }
        let arguments = json!({ "variablesReference": reference, "name": name, "value": value });
        self.request(
            "setVariable",
            Some(arguments),
            PendingKind::SetVariable {
                reference,
                name: name.to_string(),
            },
        );
        Ok(())
    }

    pub fn set_next_statement(&mut self, frame_id: i64) -> Result<(), String> {
        if self.state != DebugState::Stopped {
            return Err("Setting the next statement requires a paused debug session".into());
        }
        let arguments = json!({
            "threadId": self.selected_thread.unwrap_or(1),
            "targetId": frame_id,
        });
        self.request("goto", Some(arguments), PendingKind::SetNextStatement);
        Ok(())
    }

    pub fn request_loaded_sources(&mut self) {
        if self.state == DebugState::Terminated || self.state == DebugState::Error {
            return;
        }
        self.request("loadedSources", None, PendingKind::LoadedSources);
    }

    pub fn select_thread(&mut self, thread_id: i64) {
        self.selected_thread = Some(thread_id);
        if self.state == DebugState::Stopped {
            self.frames.clear();
            self.selected_frame = None;
            self.scopes.clear();
            self.variables.clear();
            self.loaded_scopes.clear();
            self.request_stack_trace(thread_id);
        }
    }

    pub fn select_frame(&mut self, frame_id: i64) {
        if !self.frames.iter().any(|frame| frame.id == frame_id) {
            return;
        }
        self.selected_frame = Some(frame_id);
        self.scopes.clear();
        self.variables.clear();
        self.loaded_scopes.clear();
        self.requested_variables.clear();
        self.hover = None;
        self.request("scopes", Some(json!({ "frameId": frame_id })), PendingKind::Scopes);
        self.refresh_watches();
    }

    pub fn set_breakpoints(&mut self, breakpoints: &BreakpointState) {
        let changed_paths: Vec<PathBuf> = {
            let mut paths: Vec<PathBuf> = breakpoints.enabled_paths();
            for path in self.breakpoints.enabled_paths() {
                if !paths.iter().any(|existing| same_path(existing, &path)) {
                    paths.push(path);
                }
            }
            if let Some((path, _)) = &self.temp_breakpoint {
                if !paths.iter().any(|existing| same_path(existing, path)) {
                    paths.push(path.clone());
                }
            }
            paths.sort_by_key(|path| super::breakpoints::normalized_key(path));
            paths
        };
        self.breakpoints = breakpoints.clone();
        self.breakpoints.reset_verification();
        if !self.configuration_sent {
            return;
        }
        for path in changed_paths {
            self.send_source_breakpoints(&path);
        }
        self.send_function_breakpoints();
        self.send_exception_breakpoints();
    }

    pub fn apply_breakpoints(&mut self, breakpoints: &BreakpointState) {
        self.set_breakpoints(breakpoints);
    }

    fn ensure_active(&self) -> Result<(), String> {
        if self.state == DebugState::Terminated || self.state == DebugState::Error {
            Err("Debug session is not active".into())
        } else {
            Ok(())
        }
    }

    pub fn continue_(&mut self) -> Result<(), String> {
        self.ensure_active()?;
        let arguments = json!({ "threadId": self.selected_thread.unwrap_or(1) });
        self.request("continue", Some(arguments), PendingKind::Continue);
        Ok(())
    }

    pub fn pause(&mut self) -> Result<(), String> {
        self.ensure_active()?;
        let arguments = json!({ "threadId": self.selected_thread.unwrap_or(1) });
        self.request("pause", Some(arguments), PendingKind::Pause);
        Ok(())
    }

    pub fn next(&mut self) -> Result<(), String> {
        self.step("next", PendingKind::Next)
    }

    pub fn step_in(&mut self) -> Result<(), String> {
        self.step("stepIn", PendingKind::StepIn)
    }

    pub fn step_out(&mut self) -> Result<(), String> {
        self.step("stepOut", PendingKind::StepOut)
    }

    fn step(&mut self, command: &str, kind: PendingKind) -> Result<(), String> {
        self.ensure_active()?;
        if self.state != DebugState::Stopped {
            return Err("Stepping requires a paused debug session".into());
        }
        let arguments = json!({ "threadId": self.selected_thread.unwrap_or(1) });
        self.request(command, Some(arguments), kind);
        Ok(())
    }

    pub fn run_to_cursor(&mut self, path: &Path, line: usize) -> Result<(), String> {
        self.ensure_active()?;
        if self.state != DebugState::Stopped {
            return Err("Run to cursor requires a paused debug session".into());
        }
        self.temp_breakpoint = Some((path.to_path_buf(), line.max(1)));
        if self.configuration_sent {
            self.send_source_breakpoints(path);
        }
        self.continue_()
    }

    pub fn restart(&mut self) -> Result<(), String> {
        self.reset_runtime();
        self.console.push(ConsoleEntry {
            level: ConsoleLevel::Info,
            text: "Restarting debug session".into(),
        });
        if self.inline_extension.is_some() {
            let (client, out_rx, in_tx) = DapClient::inline_pair();
            self.client = client;
            self.inline_out = Some(out_rx);
            self.inline_in = Some(in_tx);
        } else if let Some(spawn) = &self.spawn {
            let client = if let Some((host, port)) = &spawn.server {
                DapClient::connect(host, *port)?
            } else if let Some(path) = &spawn.named_pipe {
                DapClient::connect_named_pipe(path)?
            } else {
                DapClient::spawn(&spawn.program, &spawn.args, spawn.cwd.as_deref(), &spawn.env)?
            };
            self.client = client;
        } else if !self.in_memory_restart {
            return Err("This session cannot be restarted".into());
        }
        self.client.clear_pending();
        self.pending.clear();
        self.state = DebugState::Starting;
        self.error = None;
        self.send_initialize();
        Ok(())
    }

    fn reset_runtime(&mut self) {
        self.capabilities = DebugCapabilities::default();
        self.threads.clear();
        self.selected_thread = None;
        self.frames.clear();
        self.selected_frame = None;
        self.scopes.clear();
        self.variables.clear();
        self.loaded_scopes.clear();
        self.requested_variables.clear();
        self.hover = None;
        self.stop_reason = None;
        self.hit_breakpoint_ids.clear();
        self.loaded_sources.clear();
        self.temp_breakpoint = None;
        self.breakpoint_updates.clear();
        self.initialized_event = false;
        self.configuration_sent = false;
        self.launch_sent = false;
        self.breakpoints.reset_verification();
        for watch in &mut self.watch_values {
            watch.value = "<not available>".into();
            watch.loading = false;
            watch.error = None;
            watch.variables_reference = 0;
        }
    }

    pub fn disconnect(&mut self, terminate_debuggee: bool) {
        if matches!(self.state, DebugState::Terminated | DebugState::Error) {
            self.client.shutdown();
            self.state = DebugState::Terminated;
            return;
        }
        let arguments = json!({ "restart": false, "terminateDebuggee": terminate_debuggee });
        let _ = self.client.request("disconnect", Some(arguments));
        self.state = DebugState::Terminated;
        self.frames.clear();
        self.selected_frame = None;
        self.hover = None;
    }

    pub fn force_stop(&mut self) {
        self.disconnect(true);
        self.client.shutdown();
    }

    pub fn hover_text(&self) -> Option<String> {
        let hover = self.hover.as_ref()?;
        let mut text = format!("{}\n{}", hover.expression, hover.result);
        if let Some(type_name) = &hover.type_name {
            text.push_str(&format!("\n{type_name}"));
        }
        Some(text)
    }

    pub fn inline_values_for(&self, path: &Path, line: usize) -> Vec<String> {
        if self.state != DebugState::Stopped {
            return Vec::new();
        }
        let Some(frame) = self
            .selected_frame
            .and_then(|id| self.frames.iter().find(|frame| frame.id == id))
            .or_else(|| self.frames.first())
        else {
            return Vec::new();
        };
        let source = frame.source.as_deref();
        if source.is_none_or(|source| !same_path(source, path)) || frame.line != line {
            return Vec::new();
        }
        let scope = self
            .scopes
            .iter()
            .find(|scope| scope.name.eq_ignore_ascii_case("Locals"))
            .or_else(|| self.scopes.iter().find(|scope| !scope.expensive));
        let Some(scope) = scope else {
            return Vec::new();
        };
        self.variables
            .get(&scope.variables_reference)
            .map(|variables| {
                variables
                    .iter()
                    .filter(|variable| !variable.name.starts_with("__"))
                    .map(|variable| format!("{} = {}", variable.name, variable.value))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn selected_frame(&self) -> Option<&StackFrameInfo> {
        self.selected_frame
            .and_then(|id| self.frames.iter().find(|frame| frame.id == id))
            .or_else(|| self.frames.first())
    }

    pub fn variable_children(&self, reference: i64) -> &[VariableInfo] {
        self.variables.get(&reference).map(Vec::as_slice).unwrap_or(&[])
    }
}

fn kind_command(kind: &PendingKind) -> &'static str {
    match kind {
        PendingKind::Initialize => "initialize",
        PendingKind::Launch => "launch",
        PendingKind::ConfigurationDone => "configurationDone",
        PendingKind::SetBreakpoints(_) => "setBreakpoints",
        PendingKind::SetFunctionBreakpoints => "setFunctionBreakpoints",
        PendingKind::SetExceptionBreakpoints => "setExceptionBreakpoints",
        PendingKind::Threads => "threads",
        PendingKind::StackTrace => "stackTrace",
        PendingKind::Scopes => "scopes",
        PendingKind::Variables { .. } => "variables",
        PendingKind::Evaluate(_) => "evaluate",
        PendingKind::SetVariable { .. } => "setVariable",
        PendingKind::SetNextStatement => "goto",
        PendingKind::LoadedSources => "loadedSources",
        PendingKind::Continue => "continue",
        PendingKind::Pause => "pause",
        PendingKind::Next => "next",
        PendingKind::StepIn => "stepIn",
        PendingKind::StepOut => "stepOut",
    }
}

fn parse_variables(value: Option<&Value>) -> Vec<VariableInfo> {
    value
        .and_then(Value::as_array)
        .map(|variables| {
            variables
                .iter()
                .map(|variable| VariableInfo {
                    name: variable
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                        .to_string(),
                    value: variable
                        .get("value")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    type_name: variable.get("type").and_then(Value::as_str).map(str::to_string),
                    variables_reference: variable
                        .get("variablesReference")
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                    evaluate_name: variable.get("evaluateName").and_then(Value::as_str).map(str::to_string),
                    named_variables: variable
                        .get("namedVariables")
                        .and_then(Value::as_u64)
                        .map(|value| value as usize),
                    indexed_variables: variable
                        .get("indexedVariables")
                        .and_then(Value::as_u64)
                        .map(|value| value as usize),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn strip_ansi(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        result.push(ch);
    }
    result
}
