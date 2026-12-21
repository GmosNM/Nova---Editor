use super::*;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::{diagnostics, logging, shell, updater};

impl EditorApp {
    pub(super) fn announce(&mut self, message: impl Into<String>) {
        let text = message.into();
        if text.trim().is_empty() {
            return;
        }
        self.live_announcement = text;
        self.live_announcement_serial = self.live_announcement_serial.wrapping_add(1);
    }

    pub(super) fn release_data_dir(&self) -> Result<PathBuf, String> {
        self.config_dir
            .clone()
            .or_else(|| app_data_directory().ok())
            .ok_or_else(|| "The Nova data directory is unavailable".to_owned())
    }

    pub(super) fn copy_diagnostics(&mut self, ctx: &egui::Context) {
        let result = self.release_data_dir().map(|directory| {
            let text = diagnostics::copy_text(&directory);
            ctx.copy_text(text);
        });
        match result {
            Ok(()) => {
                self.status = "Copied diagnostics to clipboard".to_owned();
                self.release_status = self.status.clone();
                self.announce("Diagnostics copied to clipboard");
                logging::info("diagnostics", "copied diagnostics summary to clipboard");
            }
            Err(error) => {
                self.status = format!("Could not copy diagnostics: {error}");
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
            }
        }
    }

    pub(super) fn export_diagnostics_bundle(&mut self) {
        let result = self
            .release_data_dir()
            .and_then(|directory| diagnostics::export_bundle(&directory, None));
        match result {
            Ok(path) => {
                self.status = format!("Diagnostics bundle written to {}", path.display());
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
                logging::info("diagnostics", &format!("exported diagnostics bundle {}", path.display()));
            }
            Err(error) => {
                self.status = format!("Could not export diagnostics: {error}");
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
                logging::error("diagnostics", &format!("export failed: {error}"));
            }
        }
    }

    pub(super) fn start_update_check_from_config(&mut self) {
        let updates = self.config.updates.clone();
        self.start_update_check_with(&updates);
    }

    pub(super) fn update_task_running(&self) -> bool {
        self.update_check_rx.is_some()
            || self.dev_commit_check_rx.is_some()
            || self.dev_build_rx.is_some()
    }

    pub(super) fn start_update_check_with(&mut self, updates: &settings::UpdateConfig) {
        if updates.channel == updater::UpdateChannel::Development {
            self.start_development_commit_check_with(updates);
            return;
        }
        if self.update_task_running() {
            self.release_status = "An update check is already running".to_owned();
            self.status = self.release_status.clone();
            return;
        }
        let use_github = updates.uses_github_releases();
        let manifest_url = updates.effective_manifest_url();
        let trusted_keys = updates.effective_trusted_keys();
        if !use_github {
            if manifest_url.trim().is_empty() {
                self.release_status =
                    "Set an update manifest URL in Settings to check for updates".to_owned();
                self.status = self.release_status.clone();
                self.announce(self.status.clone());
                return;
            }
            if trusted_keys.is_empty() {
                self.release_status =
                    "No trusted update signing keys are configured".to_owned();
                self.status = self.release_status.clone();
                self.announce(self.status.clone());
                return;
            }
        }
        let data_dir = match self.release_data_dir() {
            Ok(directory) => directory,
            Err(error) => {
                self.release_status = error.clone();
                self.status = format!("Update check failed: {error}");
                return;
            }
        };
        let target_exe = match env::current_exe() {
            Ok(exe) => exe,
            Err(error) => {
                self.release_status = format!("Could not locate the Nova executable: {error}");
                self.status = self.release_status.clone();
                return;
            }
        };
        let channel = updates.channel;
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let result = if use_github {
                updater::check_github_for_update(&data_dir, channel, &target_exe)
            } else {
                updater::check_for_update(
                    &data_dir,
                    &manifest_url,
                    channel,
                    &trusted_keys,
                    &target_exe,
                )
            };
            let _ = sender.send(result);
        });
        self.update_check_rx = Some(receiver);
        let source = if use_github {
            "GitHub Releases"
        } else {
            "the update manifest"
        };
        self.release_status = format!(
            "Checking {source} for the {} update channel...",
            channel.label()
        );
        self.status = self.release_status.clone();
        self.announce("Checking for updates");
    }

    pub(super) fn start_development_commit_check_with(
        &mut self,
        updates: &settings::UpdateConfig,
    ) {
        if self.update_task_running() {
            self.release_status = "An update check is already running".to_owned();
            self.status = self.release_status.clone();
            return;
        }
        let repository = updates.effective_development_repository();
        if repository.trim().is_empty() {
            self.release_status =
                "Set the Nova source repository path under Settings > Diagnostics & updates"
                    .to_owned();
            self.status = self.release_status.clone();
            self.announce(self.status.clone());
            return;
        }
        let repository_path = PathBuf::from(repository.trim());
        let repository_label = repository_path.display().to_string();
        let options = development_options(updates);
        let branch_label = options.branch.clone();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(updater::check_development_commits_with_options(
                &repository_path,
                &options,
            ));
        });
        self.dev_commit_check_rx = Some(receiver);
        self.release_status = if branch_label.is_empty() {
            format!("Checking development commits in {repository_label}...")
        } else {
            format!(
                "Checking development commits for branch {branch_label} in {repository_label}..."
            )
        };
        self.status = self.release_status.clone();
        self.announce("Checking development commits");
    }

    pub(super) fn start_development_update_with(
        &mut self,
        updates: &settings::UpdateConfig,
    ) {
        if self.update_task_running() {
            self.release_status = "An update task is already running".to_owned();
            self.status = self.release_status.clone();
            return;
        }
        let repository = updates.effective_development_repository();
        if repository.trim().is_empty() {
            self.release_status =
                "Set the Nova source repository path under Settings > Diagnostics & updates"
                    .to_owned();
            self.status = self.release_status.clone();
            self.announce(self.status.clone());
            return;
        }
        let data_dir = match self.release_data_dir() {
            Ok(directory) => directory,
            Err(error) => {
                self.release_status = format!("Development update failed: {error}");
                self.status = self.release_status.clone();
                return;
            }
        };
        let target_exe = match env::current_exe() {
            Ok(exe) => exe,
            Err(error) => {
                self.release_status =
                    format!("Could not locate the Nova executable: {error}");
                self.status = self.release_status.clone();
                return;
            }
        };
        let repository_path = PathBuf::from(repository.trim());
        let options = development_options(updates);
        let target_label = if !options.commit.trim().is_empty() {
            format!("commit {}", options.commit.trim())
        } else if !options.branch.trim().is_empty() {
            format!("branch {}", options.branch.trim())
        } else {
            "current branch".to_owned()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            updater::run_development_update(
                &data_dir,
                &repository_path,
                &target_exe,
                &options,
                worker_cancel,
                sender,
            );
        });
        self.dev_build_cancel = Some(cancel);
        self.dev_build_rx = Some(receiver);
        self.development_build_progress = None;
        self.development_build_log.clear();
        self.release_status = format!(
            "Building development update from {target_label} (cargo build --locked --release)..."
        );
        self.status = self.release_status.clone();
        self.announce("Building development update");
    }

    pub(super) fn cancel_development_build(&mut self) {
        let Some(cancel) = self.dev_build_cancel.as_ref() else {
            return;
        };
        cancel.store(true, Ordering::SeqCst);
        self.release_status = "Cancelling development build...".to_owned();
        self.status = self.release_status.clone();
        self.announce("Cancelling development build");
    }

    pub(super) fn has_previous_development_build(&self) -> bool {
        let Ok(directory) = self.release_data_dir() else {
            return false;
        };
        let Ok(target_exe) = env::current_exe() else {
            return false;
        };
        updater::backup_path(&directory, &target_exe).is_file()
    }

    pub(super) fn restore_previous_development_build(&mut self) {
        if self.update_task_running() {
            self.release_status = "An update task is already running".to_owned();
            self.status = self.release_status.clone();
            return;
        }
        let result = (|| -> Result<updater::UpdateState, String> {
            let data_dir = self.release_data_dir()?;
            let target_exe = env::current_exe()
                .map_err(|error| format!("Could not locate the Nova executable: {error}"))?;
            updater::stage_development_rollback(&data_dir, &target_exe)
        })();
        match result {
            Ok(_) => {
                self.release_status =
                    "Previous Nova executable is staged; use Restart to install update".to_owned();
                self.status = self.release_status.clone();
                self.announce(self.status.clone());
                logging::info("updater", &self.release_status);
            }
            Err(error) => {
                self.release_status = format!("Could not stage previous build: {error}");
                self.status = self.release_status.clone();
                self.announce(self.release_status.clone());
                logging::warn("updater", &self.release_status);
            }
        }
    }

    pub(super) fn maybe_auto_check_updates(&mut self) {
        if !self.config.updates.auto_check || self.update_task_running() {
            return;
        }
        if self.last_update_auto_check.elapsed() < UPDATE_AUTO_CHECK_INTERVAL {
            return;
        }
        self.last_update_auto_check = Instant::now();
        self.start_update_check_from_config();
    }

    pub(super) fn next_update_auto_check_in(&self) -> Option<Duration> {
        if !self.config.updates.auto_check || self.update_task_running() {
            return None;
        }
        Some(
            UPDATE_AUTO_CHECK_INTERVAL
                .saturating_sub(self.last_update_auto_check.elapsed()),
        )
    }

    pub(super) fn poll_update_check(&mut self) {
        let Some(receiver) = self.update_check_rx.as_ref() else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("Update check stopped unexpectedly".to_owned()))
            }
        };
        let Some(result) = result else {
            return;
        };
        self.update_check_rx = None;
        match result {
            Ok(manifest) => {
                if manifest.version != updater::current_version()
                    && updater::is_newer(&manifest.version, updater::current_version())
                {
                    self.release_status = format!(
                        "Update {} is staged and will install on restart",
                        manifest.version
                    );
                } else {
                    self.release_status =
                        format!("Nova {} is up to date (latest {})", updater::current_version(), manifest.version);
                }
                self.base_config.updates.last_checked_unix = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0);
                if self.config_dir.is_some() {
                    let config = self.base_config.clone();
                    if let Some(directory) = self.config_dir.as_deref()
                        && let Err(error) = save_editor_config(directory, &config)
                    {
                        logging::warn("updater", &format!("could not save update check time: {error}"));
                    }
                }
                self.status = self.release_status.clone();
                self.announce(self.status.clone());
                logging::info("updater", &self.release_status);
            }
            Err(error) => {
                self.release_status = format!("Update check failed: {error}");
                self.status = self.release_status.clone();
                self.announce(self.release_status.clone());
                logging::warn("updater", &format!("update check failed: {error}"));
            }
        }
    }

    pub(super) fn poll_development_update(&mut self) {
        if let Some(receiver) = self.dev_commit_check_rx.as_ref() {
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Development commit check stopped unexpectedly".to_owned()))
                }
            };
            if let Some(result) = result {
                self.dev_commit_check_rx = None;
                match result {
                    Ok(check) => {
                        let count = check.commits.len();
                        self.development_commits = check.commits;
                        self.development_branches = check.branches;
                        self.development_current_branch = check.current_branch;
                        self.release_status = if count == 0 {
                            format!(
                                "Development mode: no new commits relative to {}",
                                check.target
                            )
                        } else {
                            format!(
                                "Development mode: {count} new commit{} from {}; click Add commits & build or select a commit",
                                if count == 1 { "" } else { "s" },
                                check.target
                            )
                        };
                        self.status = self.release_status.clone();
                        self.announce(self.status.clone());
                        logging::info("updater", &self.release_status);
                    }
                    Err(error) => {
                        self.release_status =
                            format!("Development commit check failed: {error}");
                        self.status = self.release_status.clone();
                        self.announce(self.release_status.clone());
                        logging::warn("updater", &self.release_status);
                    }
                }
            }
        }
        let mut events = Vec::new();
        if let Some(receiver) = self.dev_build_rx.as_ref() {
            loop {
                match receiver.try_recv() {
                    Ok(event) => events.push(event),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        events.push(updater::DevelopmentBuildEvent::Finished(Err(
                            "Development build stopped unexpectedly".to_owned(),
                        )));
                        break;
                    }
                }
            }
        }
        for event in events {
            if self.dev_build_rx.is_none() {
                continue;
            }
            match event {
                updater::DevelopmentBuildEvent::Stage { step, total, label } => {
                    self.development_build_progress = Some((step, total, label.clone()));
                    self.release_status =
                        format!("Development build ({step}/{total}): {label}");
                    self.status = self.release_status.clone();
                }
                updater::DevelopmentBuildEvent::Log(line) => {
                    const MAX_DEVELOPMENT_LOG_LINES: usize = 500;
                    if self.development_build_log.len() >= MAX_DEVELOPMENT_LOG_LINES {
                        self.development_build_log.remove(0);
                    }
                    self.development_build_log.push(line);
                }
                updater::DevelopmentBuildEvent::Finished(result) => {
                    self.dev_build_rx = None;
                    self.dev_build_cancel = None;
                    self.development_build_progress = None;
                    match result {
                        Ok(build) => {
                            let added = build.commits.len();
                            self.development_commits.clear();
                            self.release_status = if added > 0 {
                                format!(
                                    "Development build {} from commit {} is staged ({} commit{} added); use Restart to install update",
                                    build.version,
                                    build.commit,
                                    added,
                                    if added == 1 { "" } else { "s" }
                                )
                            } else {
                                format!(
                                    "Development build {} from commit {} is staged; use Restart to install update",
                                    build.version, build.commit
                                )
                            };
                            self.status = self.release_status.clone();
                            self.announce(self.status.clone());
                            logging::info("updater", &self.release_status);
                        }
                        Err(error) => {
                            self.release_status = format!("Development update failed: {error}");
                            self.status = self.release_status.clone();
                            self.announce(self.release_status.clone());
                            logging::warn("updater", &self.release_status);
                        }
                    }
                }
                updater::DevelopmentBuildEvent::Cancelled => {
                    self.dev_build_rx = None;
                    self.dev_build_cancel = None;
                    self.development_build_progress = None;
                    self.release_status = "Development build cancelled".to_owned();
                    self.status = self.release_status.clone();
                    self.announce(self.status.clone());
                    logging::info("updater", "development build cancelled");
                }
            }
        }
    }

    pub(super) fn update_status_line(&self) -> Option<String> {
        if !self.release_status.trim().is_empty() {
            return Some(self.release_status.clone());
        }
        let directory = self.release_data_dir().ok()?;
        let state = updater::read_state(&directory)?;
        if state.phase.is_empty() {
            None
        } else {
            Some(state.status_label())
        }
    }

    pub(super) fn restart_to_install_update(&mut self, ctx: &egui::Context) {
        if self.tabs.iter().any(|(_, document)| document.modified) {
            self.release_status =
                "Save or close modified files before restarting to install the update".to_owned();
            self.status = self.release_status.clone();
            self.announce(self.status.clone());
            return;
        }
        let directory = match self.release_data_dir() {
            Ok(directory) => directory,
            Err(error) => {
                self.release_status = format!("Could not restart for update: {error}");
                self.status = self.release_status.clone();
                return;
            }
        };
        let Some(state) = updater::read_state(&directory) else {
            self.release_status = "No update is staged; check for updates first".to_owned();
            self.status = self.release_status.clone();
            self.announce(self.status.clone());
            return;
        };
        if state.phase != "staged" {
            self.release_status = format!(
                "Update {} is not ready to install ({})",
                state.version,
                state.status_label()
            );
            self.status = self.release_status.clone();
            self.announce(self.status.clone());
            return;
        }
        let restart_args = vec![
            "--data-dir".to_owned(),
            directory.to_string_lossy().into_owned(),
        ];
        match updater::startup_recover(&restart_args) {
            updater::StartupOutcome::SpawnedApply => {
                self.release_status = format!("Restarting to install Nova {}...", state.version);
                self.status = self.release_status.clone();
                self.announce(self.status.clone());
                self.force_quit = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {
                self.release_status =
                    "The staged update could not be started; run Check for updates again".to_owned();
                self.status = self.release_status.clone();
                self.announce(self.status.clone());
            }
        }
    }

    pub(super) fn register_shell_integration(&mut self) {
        let result = env::current_exe()
            .map_err(|error| error.to_string())
            .and_then(|exe| shell::register_shell(&exe));
        match result {
            Ok(()) => {
                self.status = "Registered Nova file associations and Open with Nova".to_owned();
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
                logging::info("shell", "registered per-user file associations");
            }
            Err(error) => {
                self.status = format!("Could not register shell integration: {error}");
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
                logging::warn("shell", &format!("registration failed: {error}"));
            }
        }
    }

    pub(super) fn unregister_shell_integration(&mut self) {
        match shell::unregister_shell() {
            Ok(()) => {
                self.status = "Removed Nova per-user shell integration".to_owned();
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
                logging::info("shell", "removed per-user file associations");
            }
            Err(error) => {
                self.status = format!("Could not remove shell integration: {error}");
                self.release_status = self.status.clone();
                self.announce(self.status.clone());
                logging::warn("shell", &format!("unregistration failed: {error}"));
            }
        }
    }
}

fn development_options(updates: &settings::UpdateConfig) -> updater::DevelopmentOptions {
    updater::DevelopmentOptions {
        branch: updates.development_branch.trim().to_owned(),
        commit: updates.development_commit.trim().to_owned(),
        check: updates.development_check,
        test: updates.development_test,
    }
}
