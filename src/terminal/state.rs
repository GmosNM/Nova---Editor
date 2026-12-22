use super::*;

impl Terminal {
    pub fn with_config(shell_config: TerminalConfig) -> Self {
        Self {
            open: false,
            input_focused: false,
            pty_sessions: Vec::new(),
            active_session: None,
            split: false,
            split_session: None,
            split_ratio: 0.5,
            split_drag_origin: None,
            next_session_id: 1,
            working_directory: None,
            focus_pending: false,
            shell_config,
            pending_output: String::new(),
            search_open: false,
            search_query: String::new(),
            search_case_sensitive: false,
            search_regex: false,
            search_error: None,
            search_index: 0,
            search_total: 0,
            search_needs_scroll: false,
            search_focus_requested: false,
            search_focused: false,
            search_signature: None,
            preferred_height: 300.0,
            pending_close: None,
            pending_close_panel: false,
            url_confirmation: None,
            rename_target: None,
            last_bell_audio: false,
            pending_announcements: Vec::new(),
            repaint_wake: pty::PtyWake::default(),
        }
    }

    pub fn set_repaint_context(&mut self, context: Option<egui::Context>) {
        self.repaint_wake.set(context);
    }

    pub fn working_directory(&self) -> Option<PathBuf> {
        self.working_directory.clone()
    }

    pub fn panel_height(&self) -> Option<f32> {
        Some(self.preferred_height)
    }

    pub fn set_panel_height(&mut self, height: f32) {
        if height.is_finite() && height >= 120.0 {
            self.preferred_height = height.clamp(120.0, 1400.0);
        }
    }

    pub fn set_shell_config(&mut self, shell_config: TerminalConfig) {
        for session in &mut self.pty_sessions {
            session.scrollback_limit = shell_config.scrollback;
            session
                .emulator
                .set_scrollback_limit(shell_config.scrollback);
            session.bell_behavior = shell_config.bell_behavior;
        }
        self.shell_config = shell_config;
    }

    pub fn set_split_ratio(&mut self, ratio: f32) {
        if ratio.is_finite() {
            self.split_ratio = ratio.clamp(0.2, 0.8);
        }
    }

    pub fn split_ratio(&self) -> f32 {
        self.split_ratio
    }

    pub fn session_infos(&self) -> Vec<TerminalSessionInfo> {
        self.pty_sessions
            .iter()
            .map(|session| TerminalSessionInfo {
                id: session.id,
                title: session.title.clone(),
                profile_name: session.profile_name.clone(),
                color: session.profile_color.clone(),
                remote: session.remote,
                shell_label: session.shell_label.clone(),
                shell_integration: session.shell_integration,
                working_directory: session.working_directory.clone(),
                alive: session.alive,
                running_command: session.running_command.clone(),
                last_exit_code: session.last_exit_code,
                commands: session.command_records().to_vec(),
                scrollback_limit: session.scrollback_limit,
            })
            .collect()
    }

    pub fn active_session_id(&self) -> Option<u64> {
        self.active_session
    }

    pub fn extension_session_snapshot(&mut self, id: u64) -> Option<TerminalExtensionSnapshot> {
        self.pty_sessions
            .iter_mut()
            .find(|session| session.id == id)
            .map(|session| TerminalExtensionSnapshot {
                alive: session.alive,
                exit_code: session.last_exit_code,
                pid: session.pid,
                working_directory: session
                    .working_directory
                    .as_ref()
                    .map(|path| path.display().to_string()),
                shell_events: std::mem::take(&mut session.pending_shell_events),
            })
    }

    pub fn extension_session_state(&self, id: u64) -> Option<(bool, Option<i32>)> {
        self.pty_sessions
            .iter()
            .find(|session| session.id == id)
            .map(|session| (session.alive, session.last_exit_code))
    }

    pub fn selected_text(&self) -> Option<String> {
        self.active_session
            .and_then(|id| self.pty_sessions.iter().find(|session| session.id == id))
            .and_then(|session| session.selected_text())
    }

    pub fn active_plain_text(&self) -> Option<String> {
        self.active_session
            .and_then(|id| self.pty_sessions.iter().find(|session| session.id == id))
            .map(|session| session.emulator.plain_text())
    }

    pub fn tail_text(&self, max_chars: usize) -> Option<String> {
        let mut text = self.active_plain_text()?;
        if text.chars().count() > max_chars {
            let skip = text.chars().count() - max_chars;
            text = text.chars().skip(skip).collect();
        }
        Some(text)
    }

    pub fn create_session_with_profile(&mut self, profile_id: &str) {
        let id = self.next_session_id;
        self.next_session_id += 1;
        let session = PtySession::new_with_profile_wake(
            id,
            self.working_directory.clone(),
            &self.shell_config,
            Some(profile_id),
            self.repaint_wake.clone(),
        );
        self.pty_sessions.push(session);
        self.active_session = Some(id);
        self.open = true;
        self.focus_pending = true;
    }

    pub fn focus_session(&mut self, id: u64) -> bool {
        if !self.pty_sessions.iter().any(|session| session.id == id) {
            return false;
        }
        self.active_session = Some(id);
        self.open = true;
        self.input_focused = true;
        self.focus_pending = true;
        true
    }

    pub fn duplicate_session(&mut self, id: u64) -> Option<u64> {
        let source = self.pty_sessions.iter().find(|session| session.id == id)?;
        let profile_id = source.profile_id.clone();
        let directory = source.working_directory.clone();
        let new_id = self.next_session_id;
        self.next_session_id += 1;
        let mut session = PtySession::new_with_profile_wake(
            new_id,
            directory,
            &self.shell_config,
            Some(&profile_id),
            self.repaint_wake.clone(),
        );
        session.profile_color = source.profile_color.clone();
        session.profile_icon = source.profile_icon.clone();
        self.pty_sessions.push(session);
        self.active_session = Some(new_id);
        self.open = true;
        self.focus_pending = true;
        Some(new_id)
    }

    pub fn rename_session(&mut self, id: u64, title: &str) {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id) {
            session.title = trimmed.chars().take(48).collect();
        }
    }

    pub fn set_session_color(&mut self, id: u64, color: &str) {
        if let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id) {
            session.profile_color = color.to_owned();
        }
    }

    pub fn move_session(&mut self, id: u64, delta: isize) -> bool {
        let Some(index) = self
            .pty_sessions
            .iter()
            .position(|session| session.id == id)
        else {
            return false;
        };
        let target = (index as isize + delta).clamp(0, self.pty_sessions.len() as isize - 1) as usize;
        if target == index {
            return false;
        }
        let session = self.pty_sessions.remove(index);
        self.pty_sessions.insert(target, session);
        true
    }

    pub fn close_session_by_id(&mut self, id: u64) -> bool {
        let Some(index) = self
            .pty_sessions
            .iter()
            .position(|session| session.id == id)
        else {
            return false;
        };
        self.pty_sessions.remove(index);
        if self.split_session == Some(id) {
            self.split = false;
            self.split_session = None;
        }
        if self.active_session == Some(id) {
            self.active_session = self
                .pty_sessions
                .get(index.min(self.pty_sessions.len().saturating_sub(1)))
                .map(|session| session.id);
        }
        if self.pty_sessions.is_empty() {
            self.open = false;
            self.active_session = None;
            self.split = false;
        }
        true
    }

    pub fn restart_session(&mut self, id: u64) {
        if let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id) {
            session.restart();
        }
    }

    pub fn stop_session(&mut self, id: u64) {
        if let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id) {
            let _ = session.sender.send(pty::PtyRequest::Shutdown);
            session.running_command = None;
        }
    }

    pub fn rerun_last_command(&mut self, id: u64) -> bool {
        let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id) else {
            return false;
        };
        let command = session
            .last_command
            .clone()
            .or_else(|| session.last_command_record().map(|record| record.command.clone()));
        let Some(command) = command.filter(|command| !command.trim().is_empty()) else {
            return false;
        };
        if !session.alive {
            return false;
        }
        session.last_command = Some(command.clone());
        session.running_command = Some(command.clone());
        session.command_started = Some(Instant::now());
        session.send_input(format!("{command}\r").as_bytes());
        true
    }

    pub fn session_running_command(&self, id: u64) -> Option<String> {
        self.pty_sessions
            .iter()
            .find(|session| session.id == id)
            .and_then(|session| session.running_command.clone())
    }

    pub fn any_running_command(&self) -> bool {
        self.pty_sessions
            .iter()
            .any(|session| session.running_command.is_some())
    }

    #[cfg(test)]
    pub fn take_bell_audio(&mut self) -> bool {
        std::mem::take(&mut self.last_bell_audio)
    }



    pub fn tab_states(&self) -> Vec<crate::settings::SessionTerminalTab> {
        self.pty_sessions
            .iter()
            .map(|session| crate::settings::SessionTerminalTab {
                profile_id: session.profile_id.clone(),
                title: session.title.clone(),
                color: session.profile_color.clone(),
                cwd: session.working_directory.clone(),
            })
            .collect()
    }

    pub fn split_enabled(&self) -> bool {
        self.split
    }

    pub fn active_tab_index(&self) -> usize {
        self.active_session
            .and_then(|id| self.pty_sessions.iter().position(|session| session.id == id))
            .unwrap_or(0)
    }

    pub fn restore_session(
        &mut self,
        tabs: &[crate::settings::SessionTerminalTab],
        active: usize,
        split: bool,
        ratio: Option<f32>,
    ) -> bool {
        if tabs.is_empty() {
            if split {
                self.split = true;
                self.split_session = self.active_session;
            }
            if let Some(ratio) = ratio {
                self.set_split_ratio(ratio);
            }
            return false;
        }
        self.pty_sessions.clear();
        self.split_session = None;
        self.active_session = None;
        self.next_session_id = 1;
        self.working_directory = None;
        let mut ids = Vec::with_capacity(tabs.len());
        for tab in tabs {
            let id = self.next_session_id;
            self.next_session_id += 1;
            let directory = tab.cwd.clone().filter(|cwd| cwd.is_dir());
            let profile = (!tab.profile_id.trim().is_empty()).then_some(tab.profile_id.as_str());
            let mut session = PtySession::new_with_profile_wake(
                id,
                directory,
                &self.shell_config,
                profile,
                self.repaint_wake.clone(),
            );
            if !tab.title.trim().is_empty() {
                session.title = tab.title.clone();
            }
            session.profile_color = tab.color.clone();
            self.pty_sessions.push(session);
            ids.push(id);
        }
        let active_index = active.min(ids.len() - 1);
        self.active_session = ids.get(active_index).copied();
        if split {
            self.split = true;
            self.split_session = ids
                .iter()
                .copied()
                .find(|id| Some(*id) != self.active_session)
                .or(self.active_session);
        }
        if let Some(ratio) = ratio {
            self.set_split_ratio(ratio);
        }
        self.focus_pending = true;
        true
    }

    #[cfg(test)]
    pub(crate) fn pending_output_for_test(&self) -> &str {
        &self.pending_output
    }

    pub fn emit_output(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.open
            && let Some(id) = self.active_session
            && let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id)
            && (!session.alive || session.received_output)
        {
            session.emulator.emit_system_output(text);
            session.follow = true;
            return;
        }
        self.pending_output.push_str(text);
        if self.pending_output.len() > 64 * 1024 {
            let mut cut = self.pending_output.len() - 64 * 1024;
            while !self.pending_output.is_char_boundary(cut) {
                cut += 1;
            }
            self.pending_output.drain(..cut);
        }
    }

    pub(super) fn flush_pending_output(&mut self) {
        if !self.open || self.pending_output.is_empty() {
            return;
        }
        if self
            .active_session
            .is_none_or(|id| !self.pty_sessions.iter().any(|session| session.id == id))
        {
            if self.pty_sessions.is_empty() {
                self.create_pty_session();
            } else {
                self.active_session = self.pty_sessions.first().map(|session| session.id);
            }
        }
        if let Some(id) = self.active_session
            && let Some(session) = self.pty_sessions.iter().find(|session| session.id == id)
            && session.alive
            && !session.received_output
        {
            return;
        }
        let pending = std::mem::take(&mut self.pending_output);
        if let Some(id) = self.active_session
            && let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id)
        {
            session.emulator.emit_system_output(&pending);
            session.follow = true;
        }
    }

    pub fn take_open_request(&mut self) -> Option<TerminalOpenRequest> {
        self.pty_sessions
            .iter_mut()
            .find_map(|session| session.pending_open.take())
    }

    pub fn request_url_confirmation(&mut self, url: String) {
        self.url_confirmation = Some(url);
    }

    #[cfg(test)]
    pub fn pending_url_confirmation(&self) -> Option<&str> {
        self.url_confirmation.as_deref()
    }

    pub(super) fn create_session_for_split(&mut self) -> Option<u64> {
        let active = self.active_session?;
        if let Some(existing) = self
            .pty_sessions
            .iter()
            .find(|session| session.id != active)
            .map(|session| session.id)
        {
            return Some(existing);
        }
        let id = self.next_session_id;
        self.next_session_id += 1;
        let mut session = PtySession::new_with_profile_wake(
            id,
            self.working_directory.clone(),
            &self.shell_config,
            None,
            self.repaint_wake.clone(),
        );
        session.focus_pending = false;
        self.pty_sessions.push(session);
        Some(id)
    }

    pub(super) fn toggle_split(&mut self) {
        if self.split {
            self.split = false;
            self.split_session = None;
            self.focus_pending = true;
            return;
        }
        if self.active_session.is_none() {
            self.create_pty_session();
        }
        if let Some(id) = self.create_session_for_split() {
            self.split = true;
            self.split_session = Some(id);
            self.focus_pending = true;
        }
    }

    pub(super) fn visible_session_ids(&self) -> Vec<u64> {
        let Some(active) = self.active_session else {
            return Vec::new();
        };
        if self.split
            && let Some(secondary) = self.split_session.filter(|id| *id != active)
        {
            let active_index = self
                .pty_sessions
                .iter()
                .position(|session| session.id == active);
            let secondary_index = self
                .pty_sessions
                .iter()
                .position(|session| session.id == secondary);
            if let (Some(active_index), Some(secondary_index)) =
                (active_index, secondary_index)
                && secondary_index < active_index
            {
                return vec![secondary, active];
            }
            return vec![active, secondary];
        }
        vec![active]
    }

    pub(super) fn toggle_search(&mut self) {
        if self.search_open {
            self.close_search();
            return;
        }
        self.search_open = true;
        self.search_focus_requested = true;
        self.search_focused = false;
        self.search_needs_scroll = true;
        self.search_index = 0;
        self.search_signature = None;
        self.focus_pending = false;
        self.input_focused = false;
        for session in &mut self.pty_sessions {
            session.focus_pending = false;
        }
    }

    pub(super) fn close_search(&mut self) {
        self.search_open = false;
        self.search_focus_requested = false;
        self.search_focused = false;
        self.focus_pending = self.active_session.is_some();
        for session in &mut self.pty_sessions {
            session.search_matches.clear();
            session.search_cache_key = None;
            session.search_computed_at = None;
            session.search_current = None;
        }
        self.search_total = 0;
        self.search_index = 0;
        self.search_signature = None;
        self.search_needs_scroll = false;
        self.search_error = None;
    }

    pub(super) fn sync_search_matches(&mut self) {
        if !self.search_open {
            for session in &mut self.pty_sessions {
                if !session.search_matches.is_empty() || session.search_current.is_some() {
                    session.search_matches.clear();
                    session.search_cache_key = None;
                    session.search_current = None;
                }
            }
            self.search_total = 0;
            self.search_index = 0;
            self.search_signature = None;
            self.search_needs_scroll = false;
            return;
        }
        let ids = self.visible_session_ids();
        let signature = (self.search_query.clone(), self.search_case_sensitive, self.search_regex);
        if self.search_signature.as_ref() != Some(&signature) {
            self.search_signature = Some(signature.clone());
            self.search_index = 0;
            self.search_needs_scroll = true;
        }
        for session in &mut self.pty_sessions {
            session.search_current = None;
            if ids.contains(&session.id) {
                session.refresh_search_with(&signature.0, signature.1, signature.2);
            } else if !session.search_matches.is_empty() {
                session.search_matches.clear();
                session.search_cache_key = None;
                session.search_computed_at = None;
            }
        }
        self.search_error = ids
            .iter()
            .filter_map(|id| self.pty_sessions.iter().find(|session| session.id == *id))
            .find_map(|session| session.search_error.clone());
        let total: usize = ids
            .iter()
            .filter_map(|id| self.pty_sessions.iter().find(|session| session.id == *id))
            .map(|session| session.search_matches.len())
            .sum();
        self.search_total = total;
        if total == 0 {
            self.search_index = 0;
        } else if self.search_index >= total {
            self.search_index = 0;
            self.search_needs_scroll = true;
        }
    }

    pub(super) fn assign_search_current(&mut self) {
        let ids = self.visible_session_ids();
        let mut remaining = self.search_index;
        let mut found = None;
        for id in ids {
            let Some(session) = self.pty_sessions.iter().find(|session| session.id == id) else {
                continue;
            };
            if remaining < session.search_matches.len() {
                found = Some((id, session.search_matches[remaining]));
                break;
            }
            remaining -= session.search_matches.len();
        }
        let scroll = self.search_needs_scroll;
        if let Some((id, found)) = found
            && let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id)
        {
            session.search_current = Some(found);
            if scroll {
                session.scroll_to_row = Some(found.row);
                session.follow = false;
            }
        }
        self.search_needs_scroll = false;
    }

    pub(super) fn show_search_bar(&mut self, ui: &mut egui::Ui, palette: &Palette) {
        egui::Frame::NONE
            .outer_margin(egui::Margin::symmetric(10, 4))
            .fill(palette.surface)
            .stroke(Stroke::new(1.0, terminal_alpha(palette.border, 150)))
            .corner_radius(egui::CornerRadius::same(9))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::new(6.0, 4.0);
                    let (icon_rect, _) = ui.allocate_exact_size(
                        egui::Vec2::new(15.0, 18.0),
                        egui::Sense::hover(),
                    );
                    paint_terminal_glyph(
                        ui.painter(),
                        TerminalGlyph::Find,
                        Pos2::new(icon_rect.left() + 7.0, icon_rect.center().y),
                        palette.muted,
                        0.72,
                    );
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut self.search_query)
                            .id_salt("terminal_search_query")
                            .hint_text("Search terminal output")
                            .desired_width(220.0)
                            .return_key(None)
                            .event_filter(egui::EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                tab: false,
                                escape: true,
                            })
                            .font(egui::TextStyle::Monospace)
                            .frame(
                                egui::Frame::NONE
                                    .fill(palette.bg)
                                    .stroke(Stroke::new(
                                        1.0,
                                        terminal_alpha(palette.border, 150),
                                    ))
                                    .corner_radius(egui::CornerRadius::same(7))
                                    .inner_margin(egui::Margin::symmetric(9, 3)),
                            ),
                    );
                    if self.search_focus_requested {
                        response.request_focus();
                        self.search_focus_requested = false;
                    }
                    self.search_focused = response.has_focus();
                    let edit_focused = self.search_focused;
                    let (enter, escape, shift) = if edit_focused {
                        ui.input(|input| {
                            (
                                input.key_pressed(Key::Enter),
                                input.key_pressed(Key::Escape),
                                input.modifiers.shift,
                            )
                        })
                    } else {
                        (false, false, false)
                    };
                    if terminal_search_toggle(
                        ui,
                        "Aa",
                        self.search_case_sensitive,
                        palette,
                    )
                    .on_hover_text("Match case")
                    .clicked()
                    {
                        self.search_case_sensitive = !self.search_case_sensitive;
                    }
                    if terminal_search_toggle(ui, ".*", self.search_regex, palette)
                        .on_hover_text("Regular expression search")
                        .clicked()
                    {
                        self.search_regex = !self.search_regex;
                    }
                    self.sync_search_matches();
                    let total = self.search_total;
                    let mut move_next = false;
                    let mut move_prev = false;
                    if total > 0 {
                        if terminal_icon_button(ui, TerminalGlyph::ArrowUp, "Previous match", 24.0, false, palette)
                            .on_hover_text("Previous match (Shift+Enter)")
                            .clicked()
                        {
                            move_prev = true;
                        }
                        if terminal_icon_button(
                            ui,
                            TerminalGlyph::ArrowDown,
                            "Next match",
                            24.0,
                            false,
                            palette,
                        )
                        .on_hover_text("Next match (Enter)")
                        .clicked()
                        {
                            move_next = true;
                        }
                        ui.label(
                            RichText::new(format!("{}/{}", self.search_index + 1, total))
                                .size(10.5)
                                .color(palette.text),
                        );
                    } else if let Some(error) = &self.search_error {
                        ui.label(
                            RichText::new(error)
                                .size(10.0)
                                .color(Color32::from_rgb(248, 113, 113)),
                        )
                        .on_hover_text(error);
                    } else {
                        ui.label(
                            RichText::new("0/0")
                                .size(10.5)
                                .color(palette.muted),
                        );
                    }
                    let mut close_search = false;
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(2.0);
                        let close_clicked = terminal_icon_button(
                            ui,
                            TerminalGlyph::Close,
                            "Close search",
                            24.0,
                            false,
                            palette,
                        )
                        .on_hover_text("Close search (Esc)")
                        .clicked();
                        if close_clicked {
                            close_search = true;
                        }
                    });
                    if close_search {
                        self.close_search();
                        return;
                    }
                    if escape {
                        self.close_search();
                        return;
                    }
                    if total > 0 {
                        if enter {
                            if shift {
                                move_prev = true;
                            } else {
                                move_next = true;
                            }
                        }
                        if move_next {
                            self.search_index = (self.search_index + 1) % total;
                            self.search_needs_scroll = true;
                        }
                        if move_prev {
                            self.search_index = (self.search_index + total - 1) % total;
                            self.search_needs_scroll = true;
                        }
                    }
                    self.assign_search_current();
                });
            });
    }
    pub fn show_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &Palette,
    ) -> egui::Response {
        let response = egui::Panel::bottom("terminal")
            .default_size(self.preferred_height)
            .min_size(150.0)
            .resizable(true)
            .frame(egui::Frame::NONE.fill(palette.panel))
            .show(ui, |ui| {
                self.show(ui, ctx, palette);
            })
            .response;
        let height = response.rect.height();
        if height.is_finite() && height >= 120.0 {
            self.preferred_height = height;
        }
        response
    }

    pub fn start_task_session(&mut self, spec: TerminalTaskSpec) -> Result<u64, String> {
        let directory = std::fs::canonicalize(&spec.directory)
            .map_err(|error| format!("Could not resolve task directory: {error}"))?;
        if !directory.is_dir() {
            return Err("Task working directory is not a folder".into());
        }
        let mut config = self.shell_config.clone();
        config.shell = TerminalShell::Custom;
        config.custom_command.clear();
        config.default_profile = "task".into();
        config.profiles = vec![TerminalProfile {
            id: "task".into(),
            name: spec.title.clone(),
            shell: TerminalShell::Custom,
            custom_command: spec.command_line,
            env: spec.env,
            ..TerminalProfile::default()
        }];
        config.shell_integration = false;
        let id = self.next_session_id;
        self.next_session_id += 1;
        let mut session = PtySession::new_with_profile_wake(
            id,
            Some(directory),
            &config,
            None,
            self.repaint_wake.clone(),
        );
        if !session.alive {
            return Err("Could not start the task terminal".into());
        }
        session.title = spec.title;
        session.shell_label = spec.shell_label.clone();
        session.profile_name = spec.shell_label;
        session.task_mode = true;
        session.task_output_next_row = 0;
        session.task_finished_reported = false;
        self.pty_sessions.push(session);
        self.active_session = Some(id);
        self.open = true;
        self.input_focused = false;
        self.focus_pending = true;
        Ok(id)
    }

    pub fn poll_task_session(&mut self, session_id: u64) -> TerminalTaskUpdate {
        let Some(session) = self
            .pty_sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        else {
            return TerminalTaskUpdate {
                output: String::new(),
                finished: Some(None),
            };
        };
        if !session.task_mode {
            return TerminalTaskUpdate {
                output: String::new(),
                finished: Some(None),
            };
        }
        let _ = session.poll_results();
        let finished_now = !session.alive && !session.task_finished_reported;
        let output = session.take_task_output(finished_now);
        let finished = if finished_now {
            session.task_finished_reported = true;
            Some(session.last_exit_code)
        } else {
            None
        };
        TerminalTaskUpdate { output, finished }
    }

    pub fn stop_task_session(&mut self, session_id: u64) {
        if let Some(session) = self
            .pty_sessions
            .iter_mut()
            .find(|session| session.id == session_id)
        {
            let _ = session.sender.send(pty::PtyRequest::Shutdown);
        }
    }

    pub fn run_in_new_session(&mut self, directory: &Path, command: &str) -> Result<(), String> {
        let directory = std::fs::canonicalize(directory).map_err(|error| error.to_string())?;
        if !directory.is_dir() {
            return Err("Project directory is not a folder".into());
        }
        let id = self.next_session_id;
        self.next_session_id += 1;
        let mut session = PtySession::new_with_profile_wake(
            id,
            Some(directory),
            &self.shell_config,
            None,
            self.repaint_wake.clone(),
        );
        if !session.alive {
            return Err("Could not start the terminal command".into());
        }
        session.send_input(format!("{}\r", command.trim()).as_bytes());
        if !session.alive {
            return Err("Could not start the terminal command".into());
        }
        self.pty_sessions.push(session);
        self.active_session = Some(id);
        self.open = true;
        self.input_focused = false;
        self.focus_pending = true;
        Ok(())
    }

    pub fn create_extension_session(
        &mut self,
        title: &str,
        shell_path: Option<&str>,
        shell_args: &[String],
        cwd: Option<&Path>,
        env: BTreeMap<String, String>,
        color: Option<&str>,
        icon: Option<&str>,
        hide_from_user: bool,
    ) -> Result<u64, String> {
        let directory = if let Some(path) = cwd {
            let directory = std::fs::canonicalize(path)
                .map_err(|error| format!("Could not resolve terminal directory: {error}"))?;
            if !directory.is_dir() {
                return Err("Terminal working directory is not a folder".into());
            }
            Some(normalize_terminal_path(directory))
        } else {
            self.working_directory.clone()
        };
        let mut config = self.shell_config.clone();
        let shell_path = shell_path
            .map(str::trim)
            .filter(|path| !path.is_empty());
        let title = if title.trim().is_empty() {
            "Nova Terminal"
        } else {
            title.trim()
        };
        let profile = TerminalProfile {
            id: "extension".to_owned(),
            name: title.chars().take(64).collect(),
            shell: if shell_path.is_some() {
                TerminalShell::Custom
            } else {
                config.shell
            },
            custom_command: shell_path.unwrap_or("").to_owned(),
            args: extension_shell_args_line(shell_args),
            cwd: String::new(),
            env,
            icon: icon.unwrap_or("").chars().take(16).collect(),
            color: color.unwrap_or("").chars().take(32).collect(),
            remote: false,
        };
        config.profiles = vec![profile];
        config.default_profile = "extension".to_owned();
        let id = self.next_session_id;
        self.next_session_id += 1;
        let session = PtySession::new_with_profile_wake(
            id,
            directory,
            &config,
            Some("extension"),
            self.repaint_wake.clone(),
        );
        self.pty_sessions.push(session);
        self.active_session = Some(id);
        if !hide_from_user {
            self.open = true;
            self.input_focused = true;
            self.focus_pending = true;
        }
        Ok(id)
    }

    pub fn send_extension_text(&mut self, id: u64, text: &str, add_new_line: bool) -> bool {
        let Some(session) = self.pty_sessions.iter_mut().find(|session| session.id == id) else {
            return false;
        };
        if !session.alive {
            return false;
        }
        let mut payload = String::with_capacity(text.len() + 1);
        payload.push_str(text);
        if add_new_line && !payload.ends_with('\r') {
            payload.push('\r');
        }
        session.send_input(payload.as_bytes());
        true
    }

    pub fn show_extension_session(&mut self, id: u64, preserve_focus: bool) -> bool {
        if !self.pty_sessions.iter().any(|session| session.id == id) {
            return false;
        }
        self.active_session = Some(id);
        self.open = true;
        if !preserve_focus {
            self.input_focused = true;
            self.focus_pending = true;
        }
        true
    }

    pub fn hide_extension_session(&mut self, id: u64) -> bool {
        if self.active_session != Some(id) {
            return false;
        }
        self.open = false;
        self.input_focused = false;
        true
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.input_focused = false;
        self.focus_pending = self.open;
        if self.open && self.pty_sessions.is_empty() {
            self.create_pty_session();
        }
    }

    pub fn set_working_directory(&mut self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = std::fs::canonicalize(path)?;
        if !path.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "terminal working path is not a directory",
            ));
        }
        let path = normalize_terminal_path(path);
        self.working_directory = Some(path.clone());
        for session in &mut self.pty_sessions {
            session.change_directory(&path);
        }
        Ok(())
    }


    pub(crate) fn poll_results(&mut self) {
        let mut announcements = Vec::new();
        for session in &mut self.pty_sessions {
            let was_alive = session.alive;
            let previous_commands = session.commands.len();
            let _ = session.poll_results();
            if was_alive && !session.alive {
                let suffix = session
                    .last_exit_code
                    .map(|code| format!(" (exit code {code})"))
                    .unwrap_or_default();
                announcements.push(format!(
                    "Terminal session {} exited{suffix}",
                    session.title
                ));
            }
            if session.commands.len() > previous_commands
                && let Some(command) = session.commands.last()
            {
                let outcome = command
                    .exit_code
                    .map(|code| format!("exit code {code}"))
                    .unwrap_or_else(|| {
                        if command.success {
                            "succeeded".to_owned()
                        } else {
                            "finished".to_owned()
                        }
                    });
                announcements.push(format!(
                    "Terminal command {} finished ({outcome})",
                    command.command
                ));
            }
            if std::mem::take(&mut session.pending_bell_audio) {
                self.last_bell_audio = true;
                announcements.push("Terminal bell".to_owned());
            }
        }
        if !announcements.is_empty() {
            self.pending_announcements.extend(announcements);
        }
    }

    pub fn take_announcement(&mut self) -> Option<String> {
        if self.pending_announcements.is_empty() {
            None
        } else {
            Some(self.pending_announcements.drain(..).collect::<Vec<_>>().join(". "))
        }
    }

    pub(super) fn create_pty_session(&mut self) {
        let id = self.next_session_id;
        self.next_session_id += 1;
        self.pty_sessions.push(PtySession::new_with_profile_wake(
            id,
            self.working_directory.clone(),
            &self.shell_config,
            None,
            self.repaint_wake.clone(),
        ));
        self.active_session = Some(id);
        self.focus_pending = true;
    }

    pub(super) fn close_session(&mut self, id: u64) {
        let was_active = self.active_session == Some(id);
        let Some(index) = self
            .pty_sessions
            .iter()
            .position(|session| session.id == id)
        else {
            return;
        };
        self.pty_sessions.remove(index);
        if was_active {
            self.active_session = self.pty_sessions.first().map(|session| session.id);
            self.focus_pending = self.active_session.is_some();
        }
        if self.pty_sessions.is_empty() {
            self.input_focused = false;
            self.split = false;
            self.split_session = None;
        } else if self.split {
            let active = self.active_session;
            let valid_secondary = self.split_session.filter(|secondary| {
                Some(*secondary) != active
                    && self.pty_sessions.iter().any(|session| session.id == *secondary)
            });
            self.split_session = valid_secondary.or_else(|| {
                self.pty_sessions
                    .iter()
                    .find(|session| Some(session.id) != active)
                    .map(|session| session.id)
            });
            if self.split_session.is_none() {
                self.split = false;
            }
        }
    }
}

fn extension_shell_args_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote_extension_shell_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_extension_shell_arg(arg: &str) -> String {
    if !arg.is_empty() && arg.chars().all(|ch| !ch.is_whitespace() && ch != '"') {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
            out.push(ch);
        } else if ch == '"' {
            for _ in 0..=backslashes {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..backslashes {
        out.push('\\');
    }
    out.push('"');
    out
}

#[cfg(test)]
mod extension_terminal_tests {
    use super::*;

    #[test]
    fn extension_shell_args_quote_whitespace_and_quotes() {
        assert_eq!(quote_extension_shell_arg("-NoLogo"), "-NoLogo");
        assert_eq!(quote_extension_shell_arg("with space"), "\"with space\"");
        assert_eq!(quote_extension_shell_arg(""), "\"\"");
        assert_eq!(quote_extension_shell_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(
            extension_shell_args_line(&["-NoLogo".to_string(), "two words".to_string()]),
            "-NoLogo \"two words\""
        );
    }
}
