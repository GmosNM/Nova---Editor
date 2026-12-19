use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RemoteDiagnostic {
    pub name: String,
    pub url: String,
    pub kind: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AuthDiagnostics {
    pub remotes: Vec<RemoteDiagnostic>,
    pub credential_helpers: Vec<String>,
    pub ssh_auth_sock_configured: bool,
    pub git_ssh_command: Option<String>,
    pub warnings: Vec<String>,
}

pub(crate) fn redact_secret_text(text: &str) -> String {
    let mut value = text.to_owned();
    for key in ["token", "password", "passwd", "secret", "oauth", "access_token"] {
        let needle = format!("{key}=");
        let mut search_from = 0usize;
        loop {
            let lower = value[search_from..].to_ascii_lowercase();
            let Some(relative) = lower.find(&needle) else {
                break;
            };
            let position = search_from + relative;
            let start = position + needle.len();
            let end = value[start..]
                .find(['&', ' ', ';', '"', '\''])
                .map(|offset| start + offset)
                .unwrap_or(value.len());
            if end <= start {
                search_from = start;
                continue;
            }
            if &value[start..end] == "***" {
                search_from = end;
                continue;
            }
            value.replace_range(start..end, "***");
            search_from = start + 3;
        }
    }
    value
}

pub(crate) fn redact_remote_url(url: &str) -> (String, String) {
    let trimmed = url.trim();
    let (scheme, _) = trimmed
        .split_once("://")
        .map(|(scheme, rest)| (Some(scheme.to_ascii_lowercase()), rest))
        .unwrap_or((None, trimmed));
    let kind = match scheme.as_deref() {
        Some("http" | "https") => "http",
        Some("ssh") => "ssh",
        Some("git") => "git",
        Some("file") => "file",
        None if trimmed.contains('@') && trimmed.contains(':') => "ssh",
        None if Path::new(trimmed).is_absolute() => "file",
        _ => "other",
    };
    let redacted = if let Some((scheme, rest)) = trimmed.split_once("://") {
        if let Some((userinfo, host)) = rest.split_once('@') {
            if matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
                format!("{scheme}://***@{host}")
            } else {
                let _ = userinfo;
                format!("{scheme}://{rest}")
            }
        } else {
            trimmed.to_owned()
        }
    } else if let Some((user, host)) = trimmed.split_once('@') {
        // scp-like syntax (`git@host:path`): only the username appears, no secret.
        let _ = user;
        format!("{user}@{host}")
    } else {
        trimmed.to_owned()
    };
    let redacted = redact_secret_text(&redacted);
    (redacted, kind.to_owned())
}

pub(crate) fn diagnose_auth(repo: &Path) -> Result<AuthDiagnostics, String> {
    let mut diagnostics = AuthDiagnostics::default();
    let remotes = run_git_text(repo, &["remote", "-v"])?;
    let mut seen = HashSet::new();
    for line in remotes.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        let Some(url) = parts.next() else {
            continue;
        };
        if !seen.insert((name.to_owned(), url.to_owned())) {
            continue;
        }
        let (redacted, kind) = redact_remote_url(url);
        diagnostics.remotes.push(RemoteDiagnostic {
            name: name.to_owned(),
            url: redacted,
            kind,
        });
    }
    if let Ok(helpers) = run_git_text(repo, &["config", "--get-all", "credential.helper"]) {
        diagnostics.credential_helpers = helpers
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(redact_secret_text)
            .collect();
    }
    diagnostics.ssh_auth_sock_configured = env::var_os("SSH_AUTH_SOCK").is_some();
    diagnostics.git_ssh_command = env::var("GIT_SSH_COMMAND")
        .ok()
        .map(|value| redact_secret_text(&value));
    let has_http = diagnostics.remotes.iter().any(|remote| remote.kind == "http");
    let has_ssh = diagnostics.remotes.iter().any(|remote| remote.kind == "ssh");
    if has_http && diagnostics.credential_helpers.is_empty() {
        diagnostics.warnings.push(
            "HTTP(S) remotes are configured without a credential helper. Git may prompt or fail in background operations."
                .into(),
        );
    }
    if has_ssh && !diagnostics.ssh_auth_sock_configured && diagnostics.git_ssh_command.is_none() {
        diagnostics.warnings.push(
            "SSH remotes are configured but SSH_AUTH_SOCK is not visible to Nova. Start ssh-agent or configure a key without a passphrase."
                .into(),
        );
    }
    if diagnostics.remotes.is_empty() {
        diagnostics.warnings.push(
            "No remotes configured. Add a remote before fetching, pulling, pushing, or publishing."
                .into(),
        );
    }
    Ok(diagnostics)
}
