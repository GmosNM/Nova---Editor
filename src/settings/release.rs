use super::*;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct DiagnosticsConfig {
    pub local_crash_dumps: bool,
    pub upload_opt_in: bool,
    pub upload_endpoint: String,
    pub log_max_kb: u32,
    pub log_keep_files: u32,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            local_crash_dumps: true,
            upload_opt_in: false,
            upload_endpoint: String::new(),
            log_max_kb: 2 * 1024,
            log_keep_files: 5,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateConfig {
    pub channel: crate::platform::updater::UpdateChannel,
    pub manifest_url: String,
    pub trusted_public_keys: Vec<String>,
    pub auto_check: bool,
    pub last_checked_unix: u64,
    pub development_repository: String,
    pub development_branch: String,
    pub development_commit: String,
    pub development_check: bool,
    pub development_test: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            channel: crate::platform::updater::UpdateChannel::Stable,
            manifest_url: String::new(),
            trusted_public_keys: Vec::new(),
            auto_check: true,
            last_checked_unix: 0,
            development_repository: String::new(),
            development_branch: String::new(),
            development_commit: String::new(),
            development_check: false,
            development_test: false,
        }
    }
}

impl UpdateConfig {
    pub fn uses_github_releases(&self) -> bool {
        self.effective_manifest_url().trim().is_empty()
            && self.effective_trusted_keys().is_empty()
    }

    pub fn effective_manifest_url(&self) -> String {
        crate::platform::updater::default_manifest_url(&self.manifest_url)
    }

    pub fn effective_trusted_keys(&self) -> Vec<String> {
        crate::platform::updater::default_trusted_keys(&self.trusted_public_keys)
    }

    pub fn effective_development_repository(&self) -> String {
        let configured = self.development_repository.trim();
        if !configured.is_empty() {
            return configured.to_owned();
        }
        crate::platform::updater::default_development_repository()
    }
}
