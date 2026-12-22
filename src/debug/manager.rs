use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use serde_json::Value;

use super::{
    breakpoints::{BreakpointState, SourceBreakpoint, same_path},
    config::{
        AdapterDiscovery, DebugRequestKind, LaunchConfiguration, builtin_launch_configurations,
        adapter_spec, discover_adapter, discover_extension_adapter, merge_launch_configurations,
    },
    session::{BreakpointUpdate, DebugSession, DebugState, StackFrameInfo},
};

pub struct DebugManager {
    pub sessions: Vec<DebugSession>,
    pub active_session: Option<u64>,
    next_id: u64,
    pub launch_configs: Vec<LaunchConfiguration>,
    configured_launch_configs: Vec<LaunchConfiguration>,
    extension_adapters: Vec<(String, crate::extensions::manifest::DebugAdapterContribution)>,
    pub workspace_root: Option<PathBuf>,
    pub discoveries: Vec<AdapterDiscovery>,
    pub breakpoints: BreakpointState,
    pub breakpoints_path: Option<PathBuf>,
    pub feedback: Option<String>,
    pub pending_safety: Option<LaunchConfiguration>,
    pub pending_install: Option<AdapterDiscovery>,
    pub sidebar_open: bool,
    pub active_file: Option<PathBuf>,
    start_discovery_override: Option<AdapterDiscovery>,
}

impl Default for DebugManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DebugManager {
    pub fn new() -> Self {
        Self {
            sessions: Vec::new(),
            active_session: None,
            next_id: 1,
            launch_configs: Vec::new(),
            configured_launch_configs: Vec::new(),
            extension_adapters: Vec::new(),
            workspace_root: None,
            discoveries: Vec::new(),
            breakpoints: BreakpointState::default(),
            breakpoints_path: None,
            feedback: None,
            pending_safety: None,
            pending_install: None,
            sidebar_open: false,
            active_file: None,
            start_discovery_override: None,
        }
    }

    pub fn set_active_file(&mut self, file: Option<&Path>) {
        self.active_file = file.map(Path::to_path_buf);
    }

    #[cfg(test)]
    pub fn with_workspace(root: Option<PathBuf>, configured: &[LaunchConfiguration]) -> Self {
        let mut manager = Self::new();
        manager.sync_workspace(root, configured);
        manager
    }

    pub fn sync_workspace(&mut self, root: Option<PathBuf>, configured: &[LaunchConfiguration]) {
        let changed = match (&self.workspace_root, &root) {
            (Some(old), Some(new)) => !same_path(old, new),
            (None, None) => false,
            _ => true,
        };
        if changed {
            self.workspace_root = root.clone();
            self.breakpoints_path = root.as_ref().map(|root| root.join(".nova").join("breakpoints.json"));
            self.breakpoints = self
                .breakpoints_path
                .as_ref()
                .map(|path| BreakpointState::load(path))
                .unwrap_or_default();
        }
        self.configured_launch_configs = configured.to_vec();
        self.rebuild_launch_configs();
    }

    pub fn set_extension_adapters(
        &mut self,
        adapters: Vec<(String, crate::extensions::manifest::DebugAdapterContribution)>,
    ) {
        self.extension_adapters = adapters;
        self.rebuild_launch_configs();
    }

    fn rebuild_launch_configs(&mut self) {
        let builtin = self
            .workspace_root
            .as_deref()
            .map(builtin_launch_configurations)
            .unwrap_or_default();
        let mut configured = self.configured_launch_configs.clone();
        for (extension_id, adapter) in &self.extension_adapters {
            for template in &adapter.launch_configurations {
                if template.name.trim().is_empty() {
                    continue;
                }
                configured.push(LaunchConfiguration {
                    name: template.name.clone(),
                    adapter: format!("ext:{extension_id}:{}", adapter.id),
                    request: if template.request == "attach" {
                        DebugRequestKind::Attach
                    } else {
                        DebugRequestKind::Launch
                    },
                    program: (!template.program.trim().is_empty()).then(|| template.program.clone()),
                    args: template.args.clone(),
                    cwd: (!template.cwd.trim().is_empty()).then(|| template.cwd.clone()),
                    stop_on_entry: template.stop_on_entry,
                    console: (!template.console.trim().is_empty()).then(|| template.console.clone()),
                    framework: (!template.framework.trim().is_empty()).then(|| template.framework.clone()),
                    mode: (!template.mode.trim().is_empty()).then(|| template.mode.clone()),
                    ..Default::default()
                });
            }
        }
        self.launch_configs = merge_launch_configurations(builtin, &configured);
        self.refresh_discoveries();
    }

    fn discover_for(
        &self,
        adapter: &str,
        adapter_args: &[String],
        path_env: &str,
        pathext: &str,
        cwd: Option<&Path>,
    ) -> AdapterDiscovery {
        let trimmed = adapter.trim();
        let requested = if trimmed.is_empty() { "lldb-dap" } else { trimmed };
        let keyed = requested
            .strip_prefix("ext:")
            .and_then(|rest| rest.split_once(':'));
        if let Some((extension_id, adapter_id)) = keyed {
            if let Some((_, contribution)) = self.extension_adapters.iter().find(|(id, adapter)| {
                id.eq_ignore_ascii_case(extension_id)
                    && adapter.id.eq_ignore_ascii_case(adapter_id)
            }) {
                return discover_extension_adapter(
                    extension_id,
                    contribution,
                    adapter_args,
                    path_env,
                    pathext,
                    cwd,
                );
            }
            return AdapterDiscovery {
                adapter_id: requested.to_owned(),
                label: adapter_id.to_owned(),
                error: Some(format!(
                    "Extension debug adapter '{requested}' is not available (extension disabled or not installed)."
                )),
                ..Default::default()
            };
        }
        if adapter_spec(requested).is_none()
            && let Some((extension_id, contribution)) = self
                .extension_adapters
                .iter()
                .find(|(_, contribution)| contribution.id.eq_ignore_ascii_case(requested))
        {
            return discover_extension_adapter(
                extension_id,
                contribution,
                adapter_args,
                path_env,
                pathext,
                cwd,
            );
        }
        discover_adapter(requested, adapter_args, path_env, pathext, cwd)
    }

    pub fn refresh_discoveries(&mut self) {
        let path_env = std::env::var("PATH").unwrap_or_default();
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let cwd = self.workspace_root.as_deref();
        let mut adapters: Vec<(String, Vec<String>)> = Vec::new();
        for config in &self.launch_configs {
            let id = config.adapter_id().to_string();
            if !adapters.iter().any(|(existing, _)| existing.eq_ignore_ascii_case(&id)) {
                adapters.push((id, config.adapter_args.clone()));
            }
        }
        self.discoveries = adapters
            .iter()
            .map(|(adapter, args)| self.discover_for(adapter, args, &path_env, &pathext, cwd))
            .collect();
    }

    pub fn managed_install_command(&self, adapter_id: &str) -> Option<String> {
        match adapter_id.to_lowercase().as_str() {
            "debugpy" => Some("python -m pip install debugpy".into()),
            "dlv" => Some("go install github.com/go-delve/delve/cmd/dlv@latest".into()),
            "js-debug" => Some("npm install -g js-debug-dap".into()),
            "lldb-dap" => Some("winget install LLVM.LLVM".into()),
            "netcoredbg" => Some("Download netcoredbg from https://github.com/Samsung/netcoredbg/releases".into()),
            _ => None,
        }
    }

    pub fn request_start(&mut self, config: &LaunchConfiguration) -> Result<Option<u64>, String> {
        if config.requires_safety_confirmation() {
            self.pending_safety = Some(config.clone());
            self.feedback = Some(format!(
                "Confirm {} of '{}' before starting the debug adapter",
                config.request_name(),
                config.name
            ));
            return Ok(None);
        }
        self.start_configuration(config).map(Some)
    }

    pub fn confirm_pending_safety(&mut self) -> Result<Option<u64>, String> {
        let Some(config) = self.pending_safety.take() else {
            return Err("No debug launch is awaiting confirmation".into());
        };
        self.start_configuration(&config).map(Some)
    }

    pub fn cancel_pending_safety(&mut self) {
        self.pending_safety = None;
        self.start_discovery_override = None;
        if self.sessions.is_empty() {
            self.feedback = None;
        }
    }

    pub fn set_start_discovery_override(&mut self, discovery: Option<AdapterDiscovery>) {
        self.start_discovery_override = discovery;
    }

    pub fn drain_inline_outbound(&mut self) -> Vec<(u64, String, Value)> {
        let mut messages = Vec::new();
        for session in &mut self.sessions {
            let Some(extension_id) = session.inline_extension().map(str::to_string) else {
                continue;
            };
            for message in session.drain_inline_outbound() {
                messages.push((session.id, extension_id.clone(), message));
            }
        }
        messages
    }

    pub fn deliver_inline_message(&mut self, session_id: u64, result: Result<Value, String>) -> bool {
        self.sessions
            .iter_mut()
            .find(|session| session.id == session_id)
            .is_some_and(|session| session.deliver_inline_message(result))
    }

    pub fn start_configuration(&mut self, config: &LaunchConfiguration) -> Result<u64, String> {
        let discovery = if let Some(discovery) = self.start_discovery_override.take() {
            discovery
        } else {
            let path_env = std::env::var("PATH").unwrap_or_default();
            let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
            self.discover_for(
                &config.adapter,
                &config.adapter_args,
                &path_env,
                &pathext,
                self.workspace_root.as_deref(),
            )
        };
        if let Some(existing) = self
            .discoveries
            .iter_mut()
            .find(|existing| existing.adapter_id.eq_ignore_ascii_case(&discovery.adapter_id))
        {
            *existing = discovery.clone();
        } else {
            self.discoveries.push(discovery.clone());
        }
        if !discovery.is_available() {
            let error = discovery
                .error
                .clone()
                .unwrap_or_else(|| format!("Debug adapter '{}' was not found", config.adapter_id()));
            let message = match &discovery.install_hint {
                Some(hint) => format!("{error} {hint}"),
                None => error.clone(),
            };
            self.pending_install = Some(discovery);
            self.feedback = Some(message.clone());
            return Err(message);
        }
        let id = self.next_id;
        let session = DebugSession::start(
            id,
            config.clone(),
            &discovery,
            &self.breakpoints,
            self.workspace_root.as_deref(),
            self.active_file.as_deref(),
        )?;
        self.next_id += 1;
        self.sessions.push(session);
        self.active_session = Some(id);
        self.sidebar_open = true;
        self.feedback = Some(format!("Started debug session '{}'", config.name));
        Ok(id)
    }

    #[cfg(test)]
    pub fn add_session(&mut self, session: DebugSession) -> u64 {
        let id = session.id;
        self.next_id = self.next_id.max(id + 1);
        self.sessions.push(session);
        self.active_session = Some(id);
        id
    }

    pub fn active(&self) -> Option<&DebugSession> {
        let id = self.active_session?;
        self.sessions.iter().find(|session| session.id == id)
    }

    pub fn active_mut(&mut self) -> Option<&mut DebugSession> {
        let id = self.active_session?;
        self.sessions.iter_mut().find(|session| session.id == id)
    }

    pub fn select_session(&mut self, id: u64) {
        if self.sessions.iter().any(|session| session.id == id) {
            self.active_session = Some(id);
        }
    }

    pub fn close_session(&mut self, id: u64) {
        if let Some(index) = self.sessions.iter().position(|session| session.id == id) {
            let mut session = self.sessions.remove(index);
            session.force_stop();
            if self.active_session == Some(id) {
                self.active_session = self
                    .sessions
                    .iter()
                    .rev()
                    .find(|session| session.is_active())
                    .or_else(|| self.sessions.last())
                    .map(|session| session.id);
            }
        }
    }

    pub fn has_active_sessions(&self) -> bool {
        self.sessions.iter().any(|session| session.is_active())
    }

    pub fn needs_poll(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.is_active() || session.has_pending_requests())
    }

    pub fn poll(&mut self, now: Instant) {
        let mut updates = Vec::new();
        let mut crash_feedback = None;
        for session in &mut self.sessions {
            let was_active = session.is_active();
            session.poll(now);
            updates.extend(session.take_breakpoint_updates());
            if was_active && session.state == DebugState::Error {
                let message = session
                    .error
                    .clone()
                    .unwrap_or_else(|| "Debug adapter disconnected unexpectedly".into());
                crash_feedback = Some(format!("{}: {message}", session.name));
            }
        }
        for update in updates {
            self.apply_breakpoint_update(update);
        }
        if crash_feedback.is_some() {
            self.feedback = crash_feedback;
        }
    }

    fn apply_breakpoint_update(&mut self, update: BreakpointUpdate) {
        if let Some(entry) = self
            .breakpoints
            .source
            .iter_mut()
            .find(|entry| same_path(&entry.path, &update.path) && entry.line == update.line)
        {
            entry.verified = update.verified;
            entry.adapter_message = update.message;
        }
    }

    fn persist_breakpoints(&mut self) {
        if let Some(path) = &self.breakpoints_path {
            if let Err(error) = self.breakpoints.save(path) {
                self.feedback = Some(format!("Could not save breakpoints: {error}"));
            }
        }
    }

    fn sync_sessions_breakpoints(&mut self) {
        let breakpoints = self.breakpoints.clone();
        for session in &mut self.sessions {
            if session.state != DebugState::Terminated && session.state != DebugState::Error {
                session.apply_breakpoints(&breakpoints);
            }
        }
    }

    pub fn toggle_breakpoint(&mut self, path: &Path, line: usize) -> bool {
        let added = self.breakpoints.toggle(path, line);
        self.persist_breakpoints();
        self.sync_sessions_breakpoints();
        added
    }

    pub fn set_breakpoint(&mut self, original: &SourceBreakpoint, updated: SourceBreakpoint) {
        self.breakpoints.set_source(original, updated);
        self.persist_breakpoints();
        self.sync_sessions_breakpoints();
    }

    pub fn remove_breakpoint(&mut self, path: &Path, line: usize) -> bool {
        let removed = self.breakpoints.remove(path, line);
        if removed {
            self.persist_breakpoints();
            self.sync_sessions_breakpoints();
        }
        removed
    }

    pub fn clear_breakpoints(&mut self) {
        self.breakpoints.source.clear();
        self.persist_breakpoints();
        self.sync_sessions_breakpoints();
    }

    pub fn add_function_breakpoint(&mut self, name: &str) -> bool {
        let added = self.breakpoints.add_function(name);
        if added {
            self.persist_breakpoints();
            self.sync_sessions_breakpoints();
        }
        added
    }

    pub fn remove_function_breakpoint(&mut self, name: &str) -> bool {
        let removed = self.breakpoints.remove_function(name);
        if removed {
            self.persist_breakpoints();
            self.sync_sessions_breakpoints();
        }
        removed
    }

    pub fn toggle_exception_filter(&mut self, filter: &str, enabled: bool) {
        self.breakpoints.toggle_exception_filter(filter, enabled);
        self.persist_breakpoints();
        self.sync_sessions_breakpoints();
    }

    pub fn available_exception_filters(&self, session: &DebugSession) -> Vec<(String, String)> {
        if !session.capabilities.exception_filters.is_empty() {
            return session.capabilities.exception_filters.clone();
        }
        vec![
            ("uncaught".into(), "Uncaught Exceptions".into()),
            ("raised".into(), "Raised Exceptions".into()),
        ]
    }

    pub fn active_state(&self) -> DebugState {
        self.active().map(|session| session.state).unwrap_or(DebugState::Terminated)
    }

    pub fn is_paused(&self) -> bool {
        self.active().is_some_and(|session| session.state == DebugState::Stopped)
    }

    pub fn continue_(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.continue_()
    }

    pub fn pause(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.pause()
    }

    pub fn next(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.next()
    }

    pub fn step_in(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.step_in()
    }

    pub fn step_out(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.step_out()
    }

    pub fn run_to_cursor(&mut self, path: &Path, line: usize) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.run_to_cursor(path, line)
    }

    pub fn restart(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.restart()
    }

    pub fn stop(&mut self) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.disconnect(true);
        Ok(())
    }

    pub fn add_watch(&mut self, expression: &str) {
        if let Some(session) = self.active_mut() {
            session.add_watch(expression);
        }
    }

    pub fn remove_watch(&mut self, index: usize) {
        if let Some(session) = self.active_mut() {
            session.remove_watch(index);
        }
    }

    pub fn evaluate_console(&mut self, expression: &str) {
        if let Some(session) = self.active_mut() {
            session.evaluate_console(expression);
        }
    }

    pub fn evaluate_hover(&mut self, expression: &str) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.evaluate_hover(expression)
    }

    pub fn clear_hover(&mut self) {
        if let Some(session) = self.active_mut() {
            session.clear_hover();
        }
    }

    pub fn hover_text(&self) -> Option<String> {
        self.active().and_then(DebugSession::hover_text)
    }

    pub fn select_frame(&mut self, frame_id: i64) {
        if let Some(session) = self.active_mut() {
            session.select_frame(frame_id);
        }
    }

    pub fn select_thread(&mut self, thread_id: i64) {
        if let Some(session) = self.active_mut() {
            session.select_thread(thread_id);
        }
    }

    pub fn expand_variable(&mut self, reference: i64) {
        if let Some(session) = self.active_mut() {
            session.expand_variable(reference);
        }
    }

    pub fn edit_variable(&mut self, reference: i64, name: &str, value: &str) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.edit_variable(reference, name, value)
    }

    pub fn set_next_statement(&mut self, frame_id: i64) -> Result<(), String> {
        let session = self.active_mut().ok_or_else(|| "No active debug session".to_string())?;
        session.set_next_statement(frame_id)
    }

    pub fn request_loaded_sources(&mut self) {
        if let Some(session) = self.active_mut() {
            session.request_loaded_sources();
        }
    }

    pub fn inline_values_for(&self, path: &Path, line: usize) -> Vec<String> {
        self.active()
            .map(|session| session.inline_values_for(path, line))
            .unwrap_or_default()
    }

    pub fn selected_frame(&self) -> Option<&StackFrameInfo> {
        self.active().and_then(DebugSession::selected_frame)
    }

}
