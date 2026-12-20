use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::platform::{logging, updater};

pub(crate) const FEEDBACK_URL_ENV: &str = "NOVA_UNINSTALL_FEEDBACK_URL";
const MAX_DETAILS_CHARS: usize = 4000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct UninstallFeedback {
    pub reason: String,
    pub details: String,
    pub version: String,
    pub installed_version: String,
    pub platform: String,
    pub submitted_at_unix: u64,
}

impl UninstallFeedback {
    pub(crate) fn new(
        reason: &str,
        details: &str,
        installed_version: &str,
    ) -> Self {
        Self {
            reason: reason.trim().chars().take(120).collect(),
            details: details
                .trim()
                .chars()
                .take(MAX_DETAILS_CHARS)
                .collect(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            installed_version: installed_version.trim().to_owned(),
            platform: format!("Windows x64 ({})", std::env::consts::OS),
            submitted_at_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0),
        }
    }
}

pub(crate) fn configured_endpoint() -> Option<String> {
    let runtime = std::env::var(FEEDBACK_URL_ENV)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    runtime.or_else(|| {
        option_env!("NOVA_UNINSTALL_FEEDBACK_URL")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    })
}

pub(crate) fn payload_bytes(feedback: &UninstallFeedback) -> Result<Vec<u8>, String> {
    serde_json::to_vec(feedback).map_err(|error| error.to_string())
}

fn hidden_command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn submit(feedback: &UninstallFeedback) -> Result<String, String> {
    let endpoint = configured_endpoint().ok_or_else(|| {
        format!(
            "No uninstall feedback service is configured (set {FEEDBACK_URL_ENV} at build time)"
        )
    })?;
    updater::validate_https_url(&endpoint)?;
    let bytes = payload_bytes(feedback)?;
    let temp = std::env::temp_dir().join(format!(
        "nova-uninstall-feedback-{}-{}.json",
        std::process::id(),
        feedback.submitted_at_unix
    ));
    fs::write(&temp, &bytes).map_err(|error| error.to_string())?;
    let output = hidden_command("curl")
        .args([
            "-fsSL",
            "--max-time",
            "20",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            "User-Agent: Nova-Uninstaller",
            "--data-binary",
            &format!("@{}", temp.display()),
            &endpoint,
        ])
        .output();
    let _ = fs::remove_file(&temp);
    let output = output.map_err(|error| format!("could not start curl: {error}"))?;
    if !output.status.success() {
        let stderr = logging::redact_text(&String::from_utf8_lossy(&output.stderr));
        return Err(format!("feedback service request failed: {stderr}"));
    }
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let issue_url = response
        .get("issue_url")
        .and_then(|value| value.as_str())
        .filter(|value| value.starts_with("https://"))
        .map(str::to_owned);
    let issue_number = response.get("issue_number").and_then(|value| value.as_u64());
    match (issue_url.as_deref(), issue_number) {
        (Some(url), _) => Ok(format!("Feedback submitted as a GitHub issue: {url}")),
        (None, Some(number)) => Ok(format!(
            "Feedback submitted as GitHub issue #{number}"
        )),
        _ => Ok("Feedback submitted to the Nova issue tracker".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_payload_trims_and_limits_user_text() {
        let feedback = UninstallFeedback::new(
            "  Switching to another editor  ",
            &format!("  {}  ", "x".repeat(5000)),
            "1.0.0-rc.1",
        );
        assert_eq!(feedback.reason, "Switching to another editor");
        assert_eq!(feedback.details.chars().count(), MAX_DETAILS_CHARS);
        assert_eq!(feedback.installed_version, "1.0.0-rc.1");
        assert_eq!(feedback.version, env!("CARGO_PKG_VERSION"));
        let bytes = payload_bytes(&feedback).unwrap();
        let decoded: UninstallFeedback = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, feedback);
    }
}
