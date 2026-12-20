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

    pub(super) fn start_update_check_with(&mut self, updates: &settings::UpdateConfig) {
        if self.update_check_rx.is_some() {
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

    pub(super) fn maybe_auto_check_updates(&mut self) {
        if !self.config.updates.auto_check || self.update_check_rx.is_some() {
            return;
        }
        if self.last_update_auto_check.elapsed() < UPDATE_AUTO_CHECK_INTERVAL {
            return;
        }
        self.last_update_auto_check = Instant::now();
        self.start_update_check_from_config();
    }

    pub(super) fn next_update_auto_check_in(&self) -> Option<Duration> {
        if !self.config.updates.auto_check || self.update_check_rx.is_some() {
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
