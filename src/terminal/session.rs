use super::*;

pub(super) struct PtySession {
    pub(super) id: u64,
    pub(super) title: String,
    pub(super) shell: TerminalShell,
    pub(super) custom_shell: String,
    pub(super) shell_label: String,
    pub(super) profile_id: String,
    pub(super) profile_name: String,
    pub(super) profile_color: String,
    pub(super) profile_icon: String,
    pub(super) profile_env: BTreeMap<String, String>,
    pub(super) remote: bool,
    pub(super) shell_integration: bool,
    pub(super) scrollback_limit: usize,
    pub(super) commands: Vec<TerminalCommandRecord>,
    pub(super) running_command: Option<String>,
    pub(super) command_started: Option<Instant>,
    pub(super) last_command: Option<String>,
    pub(super) last_exit_code: Option<i32>,
    pub(super) boundary_warning: Option<String>,
    pub(super) bell_behavior: TerminalBellBehavior,
    pub(super) bell_flash_until: Option<Instant>,
    pub(super) pending_bell_audio: bool,
    pub(super) pending_paste: Option<String>,
    pub(crate) last_prompt_row: Option<usize>,
    pub(super) pending_open: Option<TerminalOpenRequest>,
    pub(super) working_directory: Option<PathBuf>,
    pub(super) emulator: emulator::TerminalEmulator,
    pub(super) pending_utf8: Vec<u8>,
    pub(super) sender: Sender<pty::PtyRequest>,
    pub(super) receiver: Receiver<pty::PtyEvent>,
    pub(super) wake: pty::PtyWake,
    pub(super) alive: bool,
    pub(super) received_output: bool,
    pub(super) follow: bool,
    pub(super) focus_pending: bool,
    pub(super) selection: Option<TerminalSelection>,
    pub(super) input_chars: Vec<char>,
    pub(super) input_cursor: usize,
    pub(super) completion: Option<CompletionState>,
    pub(super) search_matches: Vec<emulator::SearchMatch>,
    pub(super) search_cache_key: Option<(String, bool, bool)>,
    pub(super) search_error: Option<String>,
    pub(super) search_dirty: bool,
    pub(super) search_computed_at: Option<Instant>,
    pub(super) search_current: Option<emulator::SearchMatch>,
    pub(super) scroll_to_row: Option<usize>,
    pub(super) task_mode: bool,
    pub(super) task_output_next_row: usize,
    pub(super) task_finished_reported: bool,
    pub(super) pid: Option<u32>,
    pub(super) active_shell_execution: Option<u64>,
    pub(super) active_shell_output: String,
    pub(super) next_shell_execution_id: u64,
    pub(super) pending_shell_events: Vec<TerminalShellExecutionEvent>,
}

impl PtySession {
    #[cfg(test)]
    pub(super) fn new(id: u64, directory: Option<PathBuf>, config: &TerminalConfig) -> Self {
        Self::new_with_profile(id, directory, config, None)
    }

    #[cfg(test)]
    pub(super) fn new_with_profile(
        id: u64,
        directory: Option<PathBuf>,
        config: &TerminalConfig,
        requested_profile: Option<&str>,
    ) -> Self {
        Self::new_with_profile_wake(
            id,
            directory,
            config,
            requested_profile,
            pty::PtyWake::default(),
        )
    }

    pub(super) fn new_with_profile_wake(
        id: u64,
        directory: Option<PathBuf>,
        config: &TerminalConfig,
        requested_profile: Option<&str>,
        wake: pty::PtyWake,
    ) -> Self {
        let base_directory = directory
            .or_else(|| std::env::current_dir().ok())
            .map(normalize_terminal_path);
        let profile = config.active_profile(requested_profile);
        let mut startup_notice: Option<String> = None;
        let directory = resolve_profile_cwd(&profile.cwd, base_directory.clone()).or_else(|| {
            if !profile.cwd.trim().is_empty() {
                startup_notice = Some(format!(
                    "Terminal startup: profile cwd '{}' was not found; using the workspace directory",
                    profile.cwd.trim()
                ));
            }
            base_directory.clone()
        });
        let warning = if profile.uses_remote_filesystem() {
            let root = config.wsl_mount_root.trim();
            Some(if root.is_empty() {
                "Remote filesystem: this profile runs in WSL or a remote shell. Terminal paths are on the remote filesystem; local editor links inside it may not resolve.".to_owned()
            } else {
                format!(
                    "Remote filesystem: paths belong to WSL/remote shell (mounted locally at {root}). Local editor links into that filesystem can point outside the workspace."
                )
            })
        } else {
            None
        };
        let shell = profile.shell;
        let custom_shell = if shell == TerminalShell::Custom {
            expand_profile_template(&profile.custom_command, base_directory.as_deref())
        } else {
            expand_profile_template(&config.custom_command, base_directory.as_deref())
        };
        let shell_label = shell_display_name(shell, &custom_shell);
        let mut command_line = expand_profile_template(
            &profile.command_line_with(config),
            base_directory.as_deref(),
        );
        let mut integration_via_launch = false;
        if config.shell_integration {
            let (line, via_launch) = shell_integration_command_line(shell, command_line);
            command_line = line;
            integration_via_launch = via_launch;
        }
        let mut env = profile
            .env
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    expand_profile_template(value, base_directory.as_deref()),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if config.shell_integration {
            env.insert("NOVA_SHELL_INTEGRATION".into(), "1".into());
            env.insert("NOVA_TERMINAL_PROFILE".into(), profile.id.clone());
            if shell == TerminalShell::Cmd && !env.contains_key("PROMPT") {
                env.insert(
                    "PROMPT".into(),
                    "$E]133;D$E\\$E]133;A$E\\PS $P$G$E]133;B$E\\$E]7;file://localhost/$P$E\\".into(),
                );
            }
        }
        let (sender, request_receiver) = mpsc::channel();
        let (event_sender, receiver) = mpsc::channel();
        pty::spawn_worker(
            request_receiver,
            event_sender,
            directory.clone(),
            DEFAULT_PTY_COLS as u16,
            DEFAULT_PTY_ROWS as u16,
            command_line,
            env.clone(),
            wake.clone(),
        );
        let mut emulator = emulator::TerminalEmulator::new(DEFAULT_PTY_COLS, DEFAULT_PTY_ROWS);
        emulator.set_scrollback_limit(config.scrollback);
        let mut session = Self {
            id,
            title: profile.display_name().to_owned(),
            shell,
            custom_shell,
            shell_label,
            profile_id: profile.id.clone(),
            profile_name: profile.display_name().to_owned(),
            profile_color: profile.color.clone(),
            profile_icon: profile.icon.clone(),
            profile_env: env,
            remote: profile.uses_remote_filesystem(),
            shell_integration: config.shell_integration,
            scrollback_limit: config.scrollback,
            commands: Vec::new(),
            running_command: None,
            command_started: None,
            last_command: None,
            last_exit_code: None,
            boundary_warning: warning,
            bell_behavior: config.bell_behavior,
            bell_flash_until: None,
            pending_bell_audio: false,
            pending_paste: None,
            last_prompt_row: None,
            pending_open: None,
            working_directory: directory,
            emulator,
            pending_utf8: Vec::new(),
            receiver,
            sender,
            wake,
            alive: true,
            received_output: false,
            follow: true,
            focus_pending: true,
            selection: None,
            input_chars: Vec::new(),
            input_cursor: 0,
            completion: None,
            search_matches: Vec::new(),
            search_cache_key: None,
            search_error: None,
            search_dirty: true,
            search_computed_at: None,
            search_current: None,
            scroll_to_row: None,
            task_mode: false,
            task_output_next_row: 0,
            task_finished_reported: false,
            pid: None,
            active_shell_execution: None,
            active_shell_output: String::new(),
            next_shell_execution_id: 1,
            pending_shell_events: Vec::new(),
        };
        if config.shell_integration
            && !integration_via_launch
            && let Some(setup) = shell_integration_setup(shell)
        {
            session.send_input(format!("{setup}\r").as_bytes());
        }
        if let Some(notice) = startup_notice {
            session
                .emulator
                .emit_system_output(&format!("\r\n{notice}\r\n"));
        }
        session
    }

    pub(super) fn poll_results(&mut self) -> bool {
        let mut received = false;
        loop {
            match self.receiver.try_recv() {
                Ok(pty::PtyEvent::Started(pid)) => {
                    self.pid = Some(pid);
                }
                Ok(pty::PtyEvent::Output(bytes)) => {
                    let text = decode_utf8_chunk(&mut self.pending_utf8, &bytes);
                    if !text.is_empty() {
                        self.emulator.feed(&text);
                        if self.active_shell_execution.is_some() && self.active_shell_output.len() < 64 * 1024 {
                            let remaining = 64 * 1024 - self.active_shell_output.len();
                            self.active_shell_output.extend(text.chars().take(remaining));
                        }
                        self.received_output = true;
                        received = true;
                    }
                }
                Ok(pty::PtyEvent::Exited(code)) => {
                    self.last_exit_code = code;
                    received = true;
                }
                Ok(pty::PtyEvent::Closed) => {
                    if self.alive {
                        self.alive = false;
                        self.received_output = true;
                        let suffix = match self.last_exit_code {
                            Some(code) => format!("[Process exited: {code}]"),
                            None => "[Process exited]".to_owned(),
                        };
                        self.emulator
                            .feed(&format!("\r\n\x1b[90m{suffix}\x1b[0m\r\n"));
                        if let Some(execution_id) = self.active_shell_execution.take() {
                            let command_line = self
                                .running_command
                                .clone()
                                .or_else(|| self.last_command.clone())
                                .unwrap_or_default();
                            self.pending_shell_events.push(TerminalShellExecutionEvent {
                                execution_id,
                                finished: true,
                                command_line,
                                cwd: self.working_directory.clone(),
                                exit_code: self.last_exit_code,
                                output: Some(std::mem::take(&mut self.active_shell_output)),
                            });
                        }
                        if let Some(command) = self.running_command.take() {
                            let duration = self
                                .command_started
                                .take()
                                .map(|started| started.elapsed().as_millis() as u64);
                            let exit_code = self.last_exit_code;
                            self.commands.push(TerminalCommandRecord {
                                command,
                                exit_code,
                                duration_ms: duration,
                                success: exit_code.is_none_or(|code| code == 0),
                            });
                        }
                        received = true;
                    }
                }
                Ok(pty::PtyEvent::Error(error)) => {
                    if self.alive {
                        self.alive = false;
                        self.received_output = true;
                        self.emulator.feed(&format!(
                            "\r\n\x1b[31m[Terminal error: {error}]\x1b[0m\r\n\x1b[90m{}\x1b[0m\r\n",
                            terminal_startup_hint(self.shell, self.remote)
                        ));
                        received = true;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.alive {
                        self.alive = false;
                        self.received_output = true;
                        self.emulator
                            .feed("\r\n\x1b[90m[Terminal closed]\x1b[0m\r\n");
                        received = true;
                    }
                    break;
                }
            }
        }
        self.drain_shell_integration();
        let response = self.emulator.take_response();
        if !response.is_empty() {
            self.send_input(response.as_bytes());
            received = true;
        }
        if received {
            self.search_dirty = true;
        }
        received
    }

    pub(super) fn drain_shell_integration(&mut self) {
        let events = self.emulator.take_shell_events();
        for event in events {
            match event {
                emulator::ShellIntegrationEvent::PromptStart => {
                    self.last_prompt_row = Some(self.emulator.cursor_absolute_row().unwrap_or(0));
                }
                emulator::ShellIntegrationEvent::CommandInputStart => {}
                emulator::ShellIntegrationEvent::CommandExecuted => {
                    if self.running_command.is_none() {
                        self.running_command = Some(
                            self.last_command
                                .clone()
                                .unwrap_or_else(|| "command".to_owned()),
                        );
                        self.command_started = Some(Instant::now());
                    }
                    if self.active_shell_execution.is_none() {
                        let execution_id = self.next_shell_execution_id;
                        self.next_shell_execution_id += 1;
                        self.active_shell_execution = Some(execution_id);
                        self.active_shell_output.clear();
                        self.pending_shell_events.push(TerminalShellExecutionEvent {
                            execution_id,
                            finished: false,
                            command_line: self
                                .running_command
                                .clone()
                                .or_else(|| self.last_command.clone())
                                .unwrap_or_default(),
                            cwd: self.working_directory.clone(),
                            exit_code: None,
                            output: None,
                        });
                    }
                }
                emulator::ShellIntegrationEvent::CommandFinished(code) => {
                    let command_line = self
                        .running_command
                        .clone()
                        .or_else(|| self.last_command.clone())
                        .unwrap_or_default();
                    if let Some(execution_id) = self.active_shell_execution.take() {
                        self.pending_shell_events.push(TerminalShellExecutionEvent {
                            execution_id,
                            finished: true,
                            command_line: command_line.clone(),
                            cwd: self.working_directory.clone(),
                            exit_code: code,
                            output: Some(std::mem::take(&mut self.active_shell_output)),
                        });
                    }
                    if self.running_command.is_some() || self.last_command.is_some() {
                        let command = self
                            .running_command
                            .take()
                            .or_else(|| self.last_command.clone())
                            .unwrap_or_default();
                        let duration = self
                            .command_started
                            .take()
                            .map(|started| started.elapsed().as_millis() as u64);
                        self.last_exit_code = code;
                        if !command.is_empty() {
                            self.commands.push(TerminalCommandRecord {
                                command,
                                exit_code: code,
                                duration_ms: duration,
                                success: code.is_none_or(|code| code == 0),
                            });
                            if self.commands.len() > 200 {
                                self.commands.remove(0);
                            }
                        }
                    }
                }
                emulator::ShellIntegrationEvent::DirectoryChanged(directory) => {
                    if let Some(path) = directory_to_local_path(&directory) {
                        self.working_directory = Some(normalize_terminal_path(path));
                    }
                }
            }
        }
        let bells = self.emulator.take_bell_count();
        if bells > 0 {
            match self.bell_behavior {
                TerminalBellBehavior::Visual => {
                    if self.bell_flash_until.is_none() {
                        self.bell_flash_until =
                            Some(Instant::now() + Duration::from_millis(350));
                    }
                }
                TerminalBellBehavior::Audio => self.pending_bell_audio = true,
                TerminalBellBehavior::Off => {}
            }
        }
    }

    pub(super) fn command_records(&self) -> &[TerminalCommandRecord] {
        &self.commands
    }

    pub(super) fn last_command_record(&self) -> Option<&TerminalCommandRecord> {
        self.commands.last()
    }

    pub(super) fn rerun_last(&mut self) -> bool {
        let command = self
            .last_command
            .clone()
            .or_else(|| self.last_command_record().map(|record| record.command.clone()));
        let Some(command) = command.filter(|command| !command.trim().is_empty()) else {
            return false;
        };
        if !self.alive {
            return false;
        }
        self.last_command = Some(command.clone());
        self.running_command = Some(command.clone());
        self.command_started = Some(Instant::now());
        self.send_input(format!("{command}\r").as_bytes());
        true
    }

    pub(super) fn invalidate_search(&mut self) {
        self.search_dirty = true;
        self.search_matches.clear();
        self.search_cache_key = None;
        self.search_computed_at = None;
        self.search_current = None;
        self.scroll_to_row = None;
    }

    #[cfg(test)]
    pub(super) fn refresh_search(&mut self, query: &str, case_sensitive: bool) {
        self.refresh_search_with(query, case_sensitive, false);
    }

    pub(super) fn refresh_search_with(&mut self, query: &str, case_sensitive: bool, regex: bool) {
        if query.is_empty() {
            if !self.search_matches.is_empty() || self.search_current.is_some() || self.search_error.is_some() {
                self.invalidate_search();
            } else {
                self.search_dirty = false;
            }
            return;
        }
        let key = (query.to_owned(), case_sensitive, regex);
        if !self.search_dirty && self.search_cache_key.as_ref() == Some(&key) {
            return;
        }
        if self.alive
            && self.search_cache_key.as_ref() == Some(&key)
            && self
                .search_computed_at
                .is_some_and(|computed| computed.elapsed() < Duration::from_millis(120))
        {
            return;
        }
        if regex {
            match self.emulator.find_matches_regex(query, case_sensitive) {
                Ok(matches) => {
                    self.search_matches = matches;
                    self.search_error = None;
                }
                Err(error) => {
                    self.search_matches.clear();
                    self.search_error = Some(error);
                }
            }
        } else {
            self.search_matches = self.emulator.find_matches(query, case_sensitive);
            self.search_error = None;
        }
        self.search_cache_key = Some(key);
        self.search_dirty = false;
        self.search_computed_at = Some(Instant::now());
        self.search_current = None;
    }

    pub(super) fn send_input(&mut self, bytes: &[u8]) {
        if !self.alive || bytes.is_empty() {
            return;
        }
        if self
            .sender
            .send(pty::PtyRequest::Write(bytes.to_vec()))
            .is_err()
        {
            self.alive = false;
        }
    }

    pub(super) fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.clamp(2, 1000) as u16;
        let rows = rows.clamp(1, 500) as u16;
        self.emulator.resize(cols as usize, rows as usize);
        self.search_dirty = true;
        self.search_matches.clear();
        self.search_computed_at = None;
        self.search_current = None;
        if self.alive {
            let _ = self.sender.send(pty::PtyRequest::Resize { cols, rows });
        }
    }

    pub(super) fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        let (start, end) = selection.ordered();
        self.emulator
            .selected_text(start.row, start.col, end.row, end.col)
    }

    pub(super) fn selected_columns(&self, row: usize) -> Option<(usize, usize)> {
        let selection = self.selection?;
        if row >= self.emulator.total_rows() {
            return None;
        }
        let (start, end) = selection.ordered();
        if row < start.row || row > end.row {
            return None;
        }
        let cols = self.emulator.cols().max(1);
        let start_col = if row == start.row {
            start.col.min(cols - 1)
        } else {
            0
        };
        let end_col = if row == end.row {
            end.col.saturating_add(1).min(cols)
        } else {
            cols
        };
        (start_col < end_col).then_some((start_col, end_col))
    }

    pub(super) fn move_completion_selection(&mut self, delta: isize) {
        let Some(completion) = self.completion.as_mut() else {
            return;
        };
        if completion.candidates.is_empty() {
            return;
        }
        let count = completion.candidates.len() as isize;
        completion.selected =
            ((completion.selected as isize + delta).rem_euclid(count)) as usize;
    }

    pub(super) fn compute_completion(&self) -> Option<CompletionState> {
        if self.emulator.alt_active() {
            return None;
        }
        let token = current_completion_token(&self.input_chars, self.input_cursor)?;
        if !is_path_completion_context(&token.value, token.has_previous_token) {
            return None;
        }
        let candidates = path_completion_candidates(
            &token,
            self.working_directory.as_deref(),
        )?;
        Some(CompletionState {
            start: token.start,
            end: self.input_cursor.min(self.input_chars.len()),
            candidates,
            selected: 0,
        })
    }

    pub(super) fn refresh_completion(&mut self) {
        if self.emulator.alt_active() {
            self.completion = None;
            return;
        }
        self.completion = self.compute_completion();
    }

    pub(super) fn complete_on_tab(&mut self) -> bool {
        if self.emulator.alt_active() {
            self.completion = None;
            return false;
        }
        if let Some(completion) = self.completion.take() {
            if let Some(candidate) = completion
                .candidates
                .get(completion.selected.min(completion.candidates.len().saturating_sub(1)))
                .cloned()
            {
                self.apply_completion(&completion, &candidate);
                return true;
            }
            return false;
        }
        let Some(completion) = self.compute_completion() else {
            return false;
        };
        if completion.candidates.len() == 1 {
            let candidate = completion.candidates[0].clone();
            self.apply_completion(&completion, &candidate);
        } else {
            self.completion = Some(completion);
        }
        true
    }

    pub(super) fn accept_completion_at(&mut self, index: usize) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        if let Some(candidate) = completion.candidates.get(index).cloned() {
            self.apply_completion(&completion, &candidate);
        }
    }

    pub(super) fn apply_completion(&mut self, completion: &CompletionState, candidate: &PathCandidate) {
        let start = completion.start.min(self.input_chars.len());
        let end = completion.end.min(self.input_chars.len());
        if end < start {
            return;
        }
        let mut bytes = vec![0x7f; end - start];
        bytes.extend_from_slice(candidate.replacement.as_bytes());
        self.send_input(&bytes);
        let replacement: Vec<char> = candidate.replacement.chars().collect();
        let replacement_len = replacement.len();
        self.input_chars.splice(start..end, replacement);
        self.input_cursor = start + replacement_len;
        self.completion = None;
    }

    pub(super) fn reset_input_line(&mut self) {
        self.input_chars.clear();
        self.input_cursor = 0;
        self.completion = None;
    }

    pub(super) fn input_text(&mut self, text: &str) {
        if self.emulator.alt_active() {
            self.completion = None;
            return;
        }
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            let cursor = self.input_cursor.min(self.input_chars.len());
            self.input_chars.insert(cursor, ch);
            self.input_cursor = cursor + 1;
        }
        self.refresh_completion();
    }

    pub(super) fn input_paste(&mut self, text: &str) {
        if self.emulator.alt_active() {
            self.completion = None;
            return;
        }
        for ch in text.chars() {
            match ch {
                '\r' | '\n' => self.reset_input_line(),
                ch if ch.is_control() => {}
                ch => {
                    let cursor = self.input_cursor.min(self.input_chars.len());
                    self.input_chars.insert(cursor, ch);
                    self.input_cursor = cursor + 1;
                }
            }
        }
        self.refresh_completion();
    }

    pub(super) fn input_backspace(&mut self) {
        if self.input_cursor > 0 {
            let index = self.input_cursor.min(self.input_chars.len()).saturating_sub(1);
            if index < self.input_chars.len() {
                self.input_chars.remove(index);
            }
            self.input_cursor = index;
        }
        self.refresh_completion();
    }

    pub(super) fn input_delete(&mut self) {
        if self.input_cursor < self.input_chars.len() {
            self.input_chars.remove(self.input_cursor);
        }
        self.refresh_completion();
    }

    pub(super) fn input_left(&mut self) {
        self.input_cursor = self.input_cursor.saturating_sub(1);
        self.completion = None;
    }

    pub(super) fn input_right(&mut self) {
        if self.input_cursor < self.input_chars.len() {
            self.input_cursor += 1;
        }
        self.completion = None;
    }

    pub(super) fn input_home(&mut self) {
        self.input_cursor = 0;
        self.completion = None;
    }

    pub(super) fn input_end(&mut self) {
        self.input_cursor = self.input_chars.len();
        self.completion = None;
    }

    pub(super) fn input_execute(&mut self) {
        if !self.emulator.alt_active() {
            let line: String = self.input_chars.iter().collect();
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                self.last_command = Some(trimmed.to_owned());
                self.running_command = Some(trimmed.to_owned());
                self.command_started = Some(Instant::now());
            }
            if let Some(directory) =
                command_changes_directory(&line, self.working_directory.as_deref())
            {
                self.working_directory = Some(directory);
            }
        }
        self.reset_input_line();
    }

    pub(super) fn take_task_output(&mut self, finished: bool) -> String {
        if !self.task_mode {
            return String::new();
        }
        let total = self.emulator.total_rows();
        let cursor = self
            .emulator
            .cursor_absolute_row()
            .unwrap_or(0)
            .min(total.saturating_sub(1));
        let start = self.task_output_next_row.min(total);
        let end = if finished {
            cursor.saturating_add(1).min(total)
        } else {
            cursor.min(total)
        };
        if end <= start {
            return String::new();
        }
        let mut output = String::new();
        for row in start..end {
            if let Some(text) = self.emulator.row_text(row) {
                output.push_str(&text);
                output.push('\n');
            }
        }
        self.task_output_next_row = end;
        output
    }

    pub(super) fn change_directory(&mut self, path: &Path) {
        let path = normalize_terminal_path(path.to_path_buf());
        if self
            .working_directory
            .as_deref()
            .is_some_and(|current| terminal_paths_equal(current, &path))
        {
            return;
        }
        self.working_directory = Some(path);
        if self.alive {
            self.restart();
        } else {
            self.reset_input_line();
            self.selection = None;
        }
    }

    pub(super) fn restart(&mut self) {
        self.restart_with_volume(1.0);
    }

    pub(super) fn restart_with_volume(&mut self, volume: f32) {
        self.restart_with_volume_and_startup(volume, None);
    }

    pub(super) fn restart_with_volume_and_startup(&mut self, volume: f32, startup_command: Option<&str>) {
        let _ = self.sender.send(pty::PtyRequest::Shutdown);
        let mut command_line = TerminalConfig {
            shell: self.shell,
            custom_command: self.custom_shell.clone(),
            shell_integration: self.shell_integration,
            ..TerminalConfig::default()
        }
        .command_line();
        let mut integration_via_launch = false;
        if self.shell_integration {
            let (line, via_launch) = shell_integration_command_line(self.shell, command_line);
            command_line = line;
            integration_via_launch = via_launch;
        }
        let mut env = self.profile_env.clone();
        if !self.shell_integration && !env.is_empty() {
            env.remove("NOVA_SHELL_INTEGRATION");
        }
        let (sender, request_receiver) = mpsc::channel();
        let (event_sender, receiver) = mpsc::channel();
        pty::spawn_worker(
            request_receiver,
            event_sender,
            self.working_directory.clone(),
            self.emulator.cols() as u16,
            self.emulator.rows() as u16,
            command_line,
            env,
            self.wake.clone(),
        );
        self.sender = sender;
        self.receiver = receiver;
        self.pending_utf8.clear();
        self.emulator.clear();
        self.alive = true;
        self.follow = true;
        self.focus_pending = true;
        self.selection = None;
        self.pending_open = None;
        self.running_command = None;
        self.command_started = None;
        self.last_exit_code = None;
        self.task_mode = false;
        self.task_output_next_row = 0;
        self.task_finished_reported = false;
        self.reset_input_line();
        self.invalidate_search();
        if self.shell_integration
            && !integration_via_launch
            && let Some(setup) = shell_integration_setup(self.shell)
        {
            self.send_input(format!("{setup}\r").as_bytes());
        }
        let _ = volume;
        if let Some(command) = startup_command {
            self.send_input(format!("{command}\r").as_bytes());
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        let _ = self.sender.send(pty::PtyRequest::Shutdown);
    }
}


pub(crate) fn create_process_job(child: &Child) -> io::Result<OwnedHandle> {
    create_process_job_handle(child.as_raw_handle())
}

pub(crate) fn create_process_job_handle(process: HANDLE) -> io::Result<OwnedHandle> {
    // The job owns only the shell process and its descendants.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if AssignProcessToJobObject(job.as_raw_handle(), process) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}
