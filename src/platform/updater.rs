use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread::{self, JoinHandle},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::extensions::signature::{self, SignatureMetadata};
use crate::platform::{logging, paths};

const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_PACKAGE_BYTES: u64 = 256 * 1024 * 1024;
const UPDATE_STATE_FILE: &str = "state.json";
pub(crate) const GITHUB_REPOSITORY: &str = "GmosNM/Nova---Editor";
const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/GmosNM/Nova---Editor/releases?per_page=30";
const GITHUB_RELEASES_FEED: &str = "https://github.com/GmosNM/Nova---Editor/releases.atom";
const GITHUB_RELEASES_DOWNLOAD_BASE: &str =
    "https://github.com/GmosNM/Nova---Editor/releases/download";
const CHECKSUM_ASSET_NAME: &str = "SHA256SUMS.txt";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum UpdateChannel {
    #[default]
    Stable,
    Beta,
    Development,
}

impl UpdateChannel {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
            Self::Development => "development",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(Self::Stable),
            "beta" => Some(Self::Beta),
            "development" | "dev" => Some(Self::Development),
            _ => None,
        }
    }

    pub(crate) fn all() -> [Self; 3] {
        [Self::Stable, Self::Beta, Self::Development]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub channel: UpdateChannel,
    #[serde(default)]
    pub notes: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub key_id: String,
    #[serde(default)]
    pub public_key: String,
}

#[derive(Serialize)]
struct ManifestPayload<'a> {
    version: &'a str,
    channel: UpdateChannel,
    notes: &'a str,
    url: &'a str,
    sha256: &'a str,
    size: u64,
}

pub(crate) fn manifest_payload(manifest: &UpdateManifest) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&ManifestPayload {
        version: &manifest.version,
        channel: manifest.channel,
        notes: &manifest.notes,
        url: &manifest.url,
        sha256: &manifest.sha256,
        size: manifest.size,
    })
    .map_err(|error| error.to_string())
}

pub(crate) fn sign_manifest(
    manifest: &mut UpdateManifest,
    private_key: &str,
) -> Result<(), String> {
    validate_manifest_fields(manifest)?;
    let payload = manifest_payload(manifest)?;
    let metadata = signature::sign_bytes_with_private(private_key, &payload)?;
    manifest.signature = metadata.signature;
    manifest.key_id = metadata.key_id;
    manifest.public_key = metadata.public_key;
    Ok(())
}

pub(crate) fn verify_manifest(
    manifest: &UpdateManifest,
    trusted_keys: &[String],
) -> Result<String, String> {
    validate_manifest_fields(manifest)?;
    if manifest.signature.trim().is_empty() {
        return Err("update manifest is not signed".to_owned());
    }
    if trusted_keys.is_empty() {
        return Err("no trusted update signing keys are configured".to_owned());
    }
    let mut trusted: Vec<(String, String)> = Vec::new();
    for raw in trusted_keys {
        let key = raw.trim().trim_matches('"');
        let Some(bytes) = signature::decode_hex(key) else {
            continue;
        };
        if bytes.len() != 32 {
            continue;
        }
        trusted.push((signature::key_id_for(&bytes), signature::encode_hex(&bytes)));
    }
    if trusted.is_empty() {
        return Err("configured update signing keys are invalid".to_owned());
    }
    let public_key = if !manifest.public_key.trim().is_empty() {
        manifest.public_key.trim().to_ascii_lowercase()
    } else {
        let key_id = manifest.key_id.trim();
        trusted
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(key_id))
            .map(|(_, key)| key.clone())
            .ok_or_else(|| "manifest key id is not trusted".to_owned())?
    };
    let Some((trusted_id, _)) = trusted
        .iter()
        .find(|(_, key)| key.eq_ignore_ascii_case(&public_key))
    else {
        return Err("manifest is signed by an untrusted update key".to_owned());
    };
    if !manifest.key_id.trim().is_empty() && !manifest.key_id.eq_ignore_ascii_case(trusted_id) {
        return Err("manifest key id does not match the trusted key".to_owned());
    }
    let payload = manifest_payload(manifest)?;
    let metadata = SignatureMetadata {
        algorithm: "ed25519".to_owned(),
        key_id: trusted_id.clone(),
        public_key,
        signature: manifest.signature.trim().to_ascii_lowercase(),
    };
    signature::verify_metadata(&payload, &metadata)?;
    Ok(trusted_id.clone())
}

fn validate_manifest_fields(manifest: &UpdateManifest) -> Result<(), String> {
    parse_version(&manifest.version)
        .ok_or_else(|| format!("invalid update version `{}`", manifest.version))?;
    validate_https_url(&manifest.url)?;
    let digest = manifest.sha256.trim();
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("manifest sha256 must be 64 hex characters".to_owned());
    }
    if manifest.size == 0 || manifest.size > MAX_PACKAGE_BYTES {
        return Err(format!(
            "manifest package size must be between 1 and {MAX_PACKAGE_BYTES} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn validate_https_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("https://") else {
        return Err("update URLs must use https://".to_owned());
    };
    if trimmed.len() != url.len() || trimmed.contains(char::is_whitespace) {
        return Err("update URL contains whitespace".to_owned());
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.starts_with(':') || host.contains('@') {
        return Err("update URL has an invalid host".to_owned());
    }
    Ok(())
}

fn parse_version(text: &str) -> Option<(u64, u64, u64, Option<&str>)> {
    let trimmed = text.trim().trim_start_matches('v');
    let (core, prerelease) = match trimmed.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
        Some(_) => return None,
        None => (trimmed, None),
    };
    let mut parts = core.split('.');
    let major = parse_number(parts.next()?)?;
    let minor = parse_number(parts.next()?)?;
    let patch = parse_number(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, prerelease))
}

fn parse_number(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    let Some(candidate) = parse_version(candidate) else {
        return false;
    };
    let Some(current) = parse_version(current) else {
        return false;
    };
    let candidate_key = (candidate.0, candidate.1, candidate.2);
    let current_key = (current.0, current.1, current.2);
    if candidate_key != current_key {
        return candidate_key > current_key;
    }
    match (candidate.3, current.3) {
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(left), Some(right)) => left > right,
        (None, None) => false,
    }
}

pub(crate) fn default_trusted_keys(configured: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = configured
        .iter()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .collect();
    if let Some(baked) = option_env!("NOVA_UPDATE_PUBLIC_KEY") {
        for key in baked.split([',', ';', ' ', '\n']) {
            let key = key.trim();
            if !key.is_empty() && !keys.iter().any(|existing| existing.eq_ignore_ascii_case(key)) {
                keys.push(key.to_owned());
            }
        }
    }
    keys
}

pub(crate) fn default_manifest_url(configured: &str) -> String {
    let configured = configured.trim();
    if !configured.is_empty() {
        return configured.to_owned();
    }
    option_env!("NOVA_UPDATE_MANIFEST_URL")
        .unwrap_or("")
        .trim()
        .to_owned()
}

pub(crate) fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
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

fn fetch_https(url: &str, max_bytes: usize, timeout_secs: u64) -> Result<Vec<u8>, String> {
    fetch_https_with_headers(url, max_bytes, timeout_secs, &[])
}

fn fetch_https_with_headers(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
    headers: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    validate_https_url(url)?;
    let mut command = hidden_command("curl");
    command.args([
        "-fsSL",
        "--max-time",
        &timeout_secs.to_string(),
        "--max-filesize",
        &max_bytes.to_string(),
    ]);
    for (name, value) in headers {
        command.args(["-H", &format!("{name}: {value}")]);
    }
    let output = command
        .arg(url)
        .output()
        .map_err(|error| format!("could not start curl: {error}"))?;
    if !output.status.success() {
        let stderr = logging::redact_text(&String::from_utf8_lossy(&output.stderr));
        return Err(format!("update download failed: {stderr}"));
    }
    if output.stdout.len() > max_bytes {
        return Err("update download exceeded the size limit".to_owned());
    }
    Ok(output.stdout)
}

pub(crate) fn fetch_manifest(
    url: &str,
    expected_channel: UpdateChannel,
    trusted_keys: &[String],
) -> Result<UpdateManifest, String> {
    let bytes = fetch_https(url, MAX_MANIFEST_BYTES, 20)?;
    let manifest: UpdateManifest = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid update manifest: {error}"))?;
    if manifest.channel != expected_channel {
        return Err(format!(
            "update manifest channel `{}` does not match `{}`",
            manifest.channel.label(),
            expected_channel.label()
        ));
    }
    verify_manifest(&manifest, trusted_keys)?;
    Ok(manifest)
}

pub(crate) fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let digest = Sha256::digest(&bytes);
    Ok(signature::encode_hex(&digest))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct UpdateState {
    pub phase: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub channel: UpdateChannel,
    #[serde(default)]
    pub target_exe: String,
    #[serde(default)]
    pub staged_exe: String,
    #[serde(default)]
    pub backup_exe: String,
    #[serde(default)]
    pub previous_version: String,
    #[serde(default)]
    pub health_started: bool,
    #[serde(default)]
    pub installed_at: String,
    #[serde(default)]
    pub failed_versions: Vec<String>,
}

impl UpdateState {
    pub(crate) fn status_label(&self) -> String {
        match self.phase.as_str() {
            "staged" => format!("Update {} is staged and will install on restart", self.version),
            "awaiting_health" => format!("Update {} is awaiting startup health check", self.version),
            "healthy" => format!("Updated to version {}", self.version),
            "rolled_back" => format!(
                "Update {} failed to start and was rolled back",
                self.version
            ),
            other => format!("Update state: {other}"),
        }
    }
}

pub(crate) fn updates_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

pub(crate) fn state_path(data_dir: &Path) -> PathBuf {
    updates_dir(data_dir).join(UPDATE_STATE_FILE)
}

pub(crate) fn read_state(data_dir: &Path) -> Option<UpdateState> {
    let bytes = fs::read(state_path(data_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn write_state(data_dir: &Path, state: &UpdateState) -> Result<(), String> {
    let dir = updates_dir(data_dir);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(state).map_err(|error| error.to_string())?;
    crate::platform::fs::atomic_replace_file(&dir.join(UPDATE_STATE_FILE), &bytes)
        .map_err(|error| error.to_string())
}

pub(crate) fn backup_path(data_dir: &Path, target_exe: &Path) -> PathBuf {
    let name = target_exe
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Nova.exe");
    updates_dir(data_dir).join("backup").join(format!("{name}.previous"))
}

pub(crate) fn staged_path(data_dir: &Path) -> PathBuf {
    updates_dir(data_dir).join("staged").join("Nova.exe")
}

pub(crate) fn stage_package_file(
    data_dir: &Path,
    manifest: &UpdateManifest,
    package_file: &Path,
    target_exe: &Path,
) -> Result<UpdateState, String> {
    validate_manifest_fields(manifest)?;
    let bytes = fs::read(package_file)
        .map_err(|error| format!("could not read downloaded update: {error}"))?;
    if bytes.len() as u64 != manifest.size {
        return Err(format!(
            "downloaded update size {} does not match manifest size {}",
            bytes.len(),
            manifest.size
        ));
    }
    let digest = signature::encode_hex(&Sha256::digest(&bytes));
    if !digest.eq_ignore_ascii_case(manifest.sha256.trim()) {
        return Err("downloaded update checksum does not match the expected checksum".to_owned());
    }
    let staged = staged_path(data_dir);
    if let Some(parent) = staged.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    crate::platform::fs::atomic_replace_file(&staged, &bytes)
        .map_err(|error| format!("could not stage update: {error}"))?;
    let previous = read_state(data_dir)
        .map(|state| state.previous_version)
        .filter(|version| !version.is_empty())
        .unwrap_or_default();
    let state = UpdateState {
        phase: "staged".to_owned(),
        version: manifest.version.trim().to_owned(),
        channel: manifest.channel,
        target_exe: target_exe.to_string_lossy().into_owned(),
        staged_exe: staged.to_string_lossy().into_owned(),
        backup_exe: backup_path(data_dir, target_exe)
            .to_string_lossy()
            .into_owned(),
        previous_version: previous,
        health_started: false,
        installed_at: String::new(),
        failed_versions: read_state(data_dir)
            .map(|state| state.failed_versions)
            .unwrap_or_default(),
    };
    write_state(data_dir, &state)?;
    Ok(state)
}

pub(crate) fn download_and_stage(
    data_dir: &Path,
    manifest: &UpdateManifest,
    trusted_keys: &[String],
    target_exe: &Path,
) -> Result<UpdateState, String> {
    verify_manifest(manifest, trusted_keys)?;
    download_and_stage_checksum(data_dir, manifest, target_exe)
}

fn download_package_to_temp(data_dir: &Path, url: &str) -> Result<PathBuf, String> {
    validate_https_url(url)?;
    let downloads = updates_dir(data_dir).join("downloads");
    fs::create_dir_all(&downloads).map_err(|error| error.to_string())?;
    let temp = downloads.join(format!("Nova-{}.exe.download", std::process::id()));
    let _ = fs::remove_file(&temp);
    let output = hidden_command("curl")
        .args([
            "-fsSL",
            "--max-time",
            "600",
            "--max-filesize",
            &MAX_PACKAGE_BYTES.to_string(),
            "-o",
        ])
        .arg(&temp)
        .arg(url)
        .output()
        .map_err(|error| format!("could not start curl: {error}"))?;
    if !output.status.success() {
        let _ = fs::remove_file(&temp);
        let stderr = logging::redact_text(&String::from_utf8_lossy(&output.stderr));
        return Err(format!("update download failed: {stderr}"));
    }
    Ok(temp)
}

fn download_and_stage_checksum(
    data_dir: &Path,
    manifest: &UpdateManifest,
    target_exe: &Path,
) -> Result<UpdateState, String> {
    validate_manifest_fields(manifest)?;
    let temp = download_package_to_temp(data_dir, &manifest.url)?;
    let result = stage_package_file(data_dir, manifest, &temp, target_exe);
    let _ = fs::remove_file(&temp);
    result
}

fn download_and_stage_feed_checksum(
    data_dir: &Path,
    manifest: &mut UpdateManifest,
    target_exe: &Path,
) -> Result<UpdateState, String> {
    let temp = download_package_to_temp(data_dir, &manifest.url)?;
    let result = (|| {
        let size = fs::metadata(&temp)
            .map_err(|error| format!("could not read downloaded update: {error}"))?
            .len();
        if size == 0 || size > MAX_PACKAGE_BYTES {
            return Err(format!(
                "downloaded update size {size} is outside the allowed range"
            ));
        }
        manifest.size = size;
        stage_package_file(data_dir, manifest, &temp, target_exe)
    })();
    let _ = fs::remove_file(&temp);
    result
}

#[derive(Clone, Debug, Deserialize)]
struct GitHubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Clone, Debug, Deserialize)]
struct GitHubAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn release_version(release: &GitHubRelease) -> Option<String> {
    let version = release.tag_name.trim().trim_start_matches(['v', 'V']);
    parse_version(version)?;
    Some(version.to_owned())
}

fn release_matches_channel(version: &str, prerelease: bool, channel: UpdateChannel) -> bool {
    let Some(parsed) = parse_version(version) else {
        return false;
    };
    match channel {
        UpdateChannel::Stable => !prerelease && parsed.3.is_none(),
        UpdateChannel::Beta => true,
        UpdateChannel::Development => false,
    }
}

fn select_github_release<'a>(
    releases: &'a [GitHubRelease],
    channel: UpdateChannel,
) -> Option<(&'a GitHubRelease, String)> {
    let mut best: Option<(&GitHubRelease, String)> = None;
    let mut latest_prerelease: Option<(&GitHubRelease, String)> = None;
    for release in releases {
        if release.draft {
            continue;
        }
        let Some(version) = release_version(release) else {
            continue;
        };
        let is_prerelease = release.prerelease
            || parse_version(&version).is_some_and(|parsed| parsed.3.is_some());
        if release_matches_channel(&version, release.prerelease, channel) {
            if best.as_ref().is_none_or(|(_, best_version)| is_newer(&version, best_version)) {
                best = Some((release, version.clone()));
            }
        } else if is_prerelease
            && latest_prerelease
                .as_ref()
                .is_none_or(|(_, best_version)| is_newer(&version, best_version))
        {
            latest_prerelease = Some((release, version));
        }
    }
    if channel == UpdateChannel::Stable {
        best.or(latest_prerelease)
    } else {
        best
    }
}

fn parse_checksum_file(text: &str, asset_name: &str) -> Option<String> {
    let asset = asset_name.trim();
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(digest) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next().map(|name| name.trim_start_matches('*')) else {
            continue;
        };
        if digest.len() == 64
            && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            && name.eq_ignore_ascii_case(asset)
        {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

fn github_asset_digest(asset: &GitHubAsset) -> Option<&str> {
    let digest = asset.digest.as_deref()?.trim();
    let hex = digest.strip_prefix("sha256:")?;
    if hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Some(hex)
    } else {
        None
    }
}

fn github_release_manifest(
    release: &GitHubRelease,
    version: &str,
    channel: UpdateChannel,
) -> Result<UpdateManifest, String> {
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(&format!("Nova-{version}-x64.exe")))
        .ok_or_else(|| {
            format!("GitHub release v{version} does not include Nova-{version}-x64.exe")
        })?;
    validate_https_url(&asset.browser_download_url)?;
    if asset.size == 0 || asset.size > MAX_PACKAGE_BYTES {
        return Err(format!(
            "GitHub update package size {} is outside the allowed range",
            asset.size
        ));
    }
    Ok(UpdateManifest {
        version: version.to_owned(),
        channel,
        notes: release.body.clone(),
        url: asset.browser_download_url.clone(),
        sha256: String::new(),
        size: asset.size,
        signature: String::new(),
        key_id: String::new(),
        public_key: String::new(),
    })
}

fn decode_xml_entities(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(index) = rest.find('&') {
        output.push_str(&rest[..index]);
        let after = &rest[index..];
        let Some(semicolon) = after.find(';') else {
            output.push_str(after);
            return output;
        };
        let entity = &after[1..semicolon];
        let decoded = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            _ => {
                let code = entity
                    .strip_prefix("#x")
                    .or_else(|| entity.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()));
                code.and_then(char::from_u32)
            }
        };
        match decoded {
            Some(character) => output.push(character),
            None => output.push_str(&after[..=semicolon]),
        }
        rest = &after[semicolon + 1..];
    }
    output.push_str(rest);
    output
}

fn xml_tag_content<'a>(block: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let start = block.find(&open)?;
    let after_open = &block[start + open.len()..];
    let content_start = start + open.len() + after_open.find('>')? + 1;
    let close = format!("</{tag}>");
    let content_end = block[content_start..].find(&close)? + content_start;
    Some(&block[content_start..content_end])
}

fn xml_attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn github_feed_download_url(tag: &str, asset_name: &str) -> Result<String, String> {
    let tag = tag.trim();
    if tag.is_empty()
        || !tag
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
    {
        return Err("GitHub release tag contains unsupported characters".to_owned());
    }
    let url = format!("{GITHUB_RELEASES_DOWNLOAD_BASE}/{tag}/{asset_name}");
    validate_https_url(&url)?;
    Ok(url)
}

fn parse_github_feed_entry(block: &str) -> Option<GitHubRelease> {
    let link_start = block.find("<link")?;
    let link_after = &block[link_start..];
    let link_tag = &link_after[..link_after.find('>')?];
    let href = xml_attribute(link_tag, "href")?;
    let tag_name = href
        .split_once("/releases/tag/")?
        .1
        .split(['?', '#'])
        .next()?
        .trim_end_matches('/');
    if tag_name.is_empty()
        || !tag_name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
    {
        return None;
    }
    let version = tag_name.trim_start_matches(['v', 'V']);
    let parsed = parse_version(version)?;
    let mut body = xml_tag_content(block, "content")
        .map(str::trim)
        .map(|content| {
            content
                .strip_prefix("<![CDATA[")
                .and_then(|inner| inner.strip_suffix("]]>"))
                .unwrap_or(content)
        })
        .map(decode_xml_entities)
        .unwrap_or_default();
    if body.trim().is_empty()
        && let Some(title) = xml_tag_content(block, "title")
    {
        body = decode_xml_entities(title);
    }
    Some(GitHubRelease {
        tag_name: tag_name.to_owned(),
        prerelease: parsed.3.is_some(),
        draft: false,
        body,
        assets: Vec::new(),
    })
}

fn parse_github_releases_feed(xml: &str) -> Vec<GitHubRelease> {
    let mut releases = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<entry>") {
        let after = &rest[start + "<entry>".len()..];
        let Some(end) = after.find("</entry>") else {
            break;
        };
        if let Some(release) = parse_github_feed_entry(&after[..end]) {
            releases.push(release);
        }
        rest = &after[end + "</entry>".len()..];
    }
    releases
}

fn github_feed_manifest(
    release: &GitHubRelease,
    version: &str,
    channel: UpdateChannel,
) -> Result<UpdateManifest, String> {
    let asset_name = format!("Nova-{version}-x64.exe");
    let url = github_feed_download_url(&release.tag_name, &asset_name)?;
    Ok(UpdateManifest {
        version: version.to_owned(),
        channel,
        notes: release.body.clone(),
        url,
        sha256: String::new(),
        size: 0,
        signature: String::new(),
        key_id: String::new(),
        public_key: String::new(),
    })
}

pub(crate) fn check_github_for_update(
    data_dir: &Path,
    channel: UpdateChannel,
    target_exe: &Path,
) -> Result<UpdateManifest, String> {
    let manifest = match check_github_api_for_update(data_dir, channel, target_exe) {
        Ok(manifest) => manifest,
        Err(api_error) => {
            logging::warn(
                "updater",
                &format!("GitHub Releases API check failed ({api_error}); trying the releases feed"),
            );
            check_github_feed_for_update(data_dir, channel, target_exe).map_err(|feed_error| {
                format!("{feed_error} (GitHub Releases API also failed: {api_error})")
            })?
        }
    };
    if is_newer(&manifest.version, current_version()) {
        logging::info(
            "updater",
            &format!(
                "staged update {} from GitHub Releases ({} channel)",
                manifest.version,
                manifest.channel.label()
            ),
        );
    }
    Ok(manifest)
}

fn check_github_api_for_update(
    data_dir: &Path,
    channel: UpdateChannel,
    target_exe: &Path,
) -> Result<UpdateManifest, String> {
    let bytes = fetch_https_with_headers(
        GITHUB_RELEASES_API,
        MAX_MANIFEST_BYTES,
        25,
        &[
            ("Accept", "application/vnd.github+json"),
            ("X-GitHub-Api-Version", "2022-11-28"),
            ("User-Agent", "Nova-Updater"),
        ],
    )?;
    let releases: Vec<GitHubRelease> = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid GitHub releases response: {error}"))?;
    let (release, version) = select_github_release(&releases, channel)
        .ok_or_else(|| format!("no published Nova releases were found for the {} channel", channel.label()))?;
    let mut manifest = github_release_manifest(release, &version, channel)?;
    if !is_newer(&manifest.version, current_version()) {
        return Ok(manifest);
    }
    let asset_name = format!("Nova-{version}-x64.exe");
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(&asset_name))
        .ok_or_else(|| format!("GitHub release v{version} is missing {asset_name}"))?;
    let checksum_asset = release
        .assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(CHECKSUM_ASSET_NAME))
        .ok_or_else(|| format!("GitHub release v{version} is missing {CHECKSUM_ASSET_NAME}"))?;
    validate_https_url(&checksum_asset.browser_download_url)?;
    let checksums = fetch_https(
        &checksum_asset.browser_download_url,
        MAX_MANIFEST_BYTES,
        20,
    )?;
    let checksum = parse_checksum_file(&String::from_utf8_lossy(&checksums), &asset_name)
        .ok_or_else(|| format!("{CHECKSUM_ASSET_NAME} does not list {asset_name}"))?;
    if let Some(digest) = github_asset_digest(asset)
        && !digest.eq_ignore_ascii_case(&checksum)
    {
        return Err("GitHub asset digest does not match SHA256SUMS.txt".to_owned());
    }
    manifest.sha256 = checksum;
    download_and_stage_checksum(data_dir, &manifest, target_exe)?;
    Ok(manifest)
}

fn check_github_feed_for_update(
    data_dir: &Path,
    channel: UpdateChannel,
    target_exe: &Path,
) -> Result<UpdateManifest, String> {
    let xml = fetch_https(GITHUB_RELEASES_FEED, MAX_MANIFEST_BYTES, 25)?;
    let releases = parse_github_releases_feed(&String::from_utf8_lossy(&xml));
    let (release, version) = select_github_release(&releases, channel).ok_or_else(|| {
        format!(
            "no published Nova releases were found for the {} channel in the GitHub releases feed",
            channel.label()
        )
    })?;
    let mut manifest = github_feed_manifest(release, &version, channel)?;
    if !is_newer(&manifest.version, current_version()) {
        return Ok(manifest);
    }
    let asset_name = format!("Nova-{version}-x64.exe");
    let checksum_url = github_feed_download_url(&release.tag_name, CHECKSUM_ASSET_NAME)?;
    let checksums = fetch_https(&checksum_url, MAX_MANIFEST_BYTES, 20)?;
    let checksum = parse_checksum_file(&String::from_utf8_lossy(&checksums), &asset_name)
        .ok_or_else(|| format!("{CHECKSUM_ASSET_NAME} does not list {asset_name}"))?;
    manifest.sha256 = checksum;
    download_and_stage_feed_checksum(data_dir, &mut manifest, target_exe)?;
    Ok(manifest)
}

pub(crate) fn mark_healthy(data_dir: &Path) -> Result<(), String> {
    let Some(mut state) = read_state(data_dir) else {
        return Ok(());
    };
    if state.phase != "awaiting_health" {
        return Ok(());
    }
    state.phase = "healthy".to_owned();
    state.health_started = false;
    state.installed_at = logging::now_iso();
    write_state(data_dir, &state)?;
    logging::info(
        "updater",
        &format!("update to {} passed startup health check", state.version),
    );
    Ok(())
}

fn state_applies(state: &UpdateState) -> bool {
    state.channel == UpdateChannel::Development
        || is_newer(&state.version, current_version())
}

pub(crate) fn install_initialized_state(data_dir: &Path) {
    // Reset any staged update that targets a version we are already running.
    if let Some(mut state) = read_state(data_dir) {
        if state.phase == "staged"
            && state.channel != UpdateChannel::Development
            && !is_newer(&state.version, current_version())
        {
            state.phase = "healthy".to_owned();
            let _ = write_state(data_dir, &state);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct HelperCommand {
    pub data_dir: String,
    pub target_exe: String,
    pub staged_exe: String,
    pub backup_exe: String,
    pub state_path: String,
    pub wait_pid: u32,
    pub restart_args: Vec<String>,
    pub version: String,
    pub channel: UpdateChannel,
    pub previous_version: String,
    pub mode: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryPlan {
    Continue,
    MarkHealthAttempted,
    Apply(HelperCommand),
    Rollback(HelperCommand),
}

pub(crate) fn plan_startup(
    state: Option<&UpdateState>,
    data_dir: &Path,
    current_exe: &Path,
    restart_args: &[String],
) -> RecoveryPlan {
    let Some(state) = state else {
        return RecoveryPlan::Continue;
    };
    match state.phase.as_str() {
        "awaiting_health" => {
            if state.health_started {
                let backup = PathBuf::from(&state.backup_exe);
                if !backup.is_file() {
                    logging::error(
                        "updater",
                        "rollback requested but the previous executable backup is missing",
                    );
                    return RecoveryPlan::Continue;
                }
                let command = HelperCommand {
                    data_dir: data_dir.to_string_lossy().into_owned(),
                    target_exe: current_exe.to_string_lossy().into_owned(),
                    staged_exe: state.staged_exe.clone(),
                    backup_exe: state.backup_exe.clone(),
                    state_path: state_path(data_dir).to_string_lossy().into_owned(),
                    wait_pid: std::process::id(),
                    restart_args: restart_args.to_vec(),
                    version: state.version.clone(),
                    channel: state.channel,
                    previous_version: state.previous_version.clone(),
                    mode: "rollback".to_owned(),
                };
                RecoveryPlan::Rollback(command)
            } else {
                RecoveryPlan::MarkHealthAttempted
            }
        }
        "staged" => {
            let staged = PathBuf::from(&state.staged_exe);
            if !staged.is_file() {
                logging::warn("updater", "staged update file is missing; skipping apply");
                return RecoveryPlan::Continue;
            }
            if state
                .failed_versions
                .iter()
                .any(|failed| failed == &state.version)
            {
                logging::warn(
                    "updater",
                    &format!(
                        "update {} previously failed to start; skipping automatic apply",
                        state.version
                    ),
                );
                return RecoveryPlan::Continue;
            }
            if !state_applies(state) {
                logging::info("updater", "staged update is not newer than this build; skipping");
                return RecoveryPlan::Continue;
            }
            let command = HelperCommand {
                data_dir: data_dir.to_string_lossy().into_owned(),
                target_exe: current_exe.to_string_lossy().into_owned(),
                staged_exe: state.staged_exe.clone(),
                backup_exe: state.backup_exe.clone(),
                state_path: state_path(data_dir).to_string_lossy().into_owned(),
                wait_pid: std::process::id(),
                restart_args: restart_args.to_vec(),
                version: state.version.clone(),
                channel: state.channel,
                previous_version: current_version().to_owned(),
                mode: "apply".to_owned(),
            };
            RecoveryPlan::Apply(command)
        }
        _ => RecoveryPlan::Continue,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartupOutcome {
    Continue,
    SpawnedApply,
    SpawnedRollback,
}

pub(crate) fn startup_recover(restart_args: &[String]) -> StartupOutcome {
    let Ok(data_dir) = paths::data_dir() else {
        return StartupOutcome::Continue;
    };
    let Ok(current_exe) = std::env::current_exe() else {
        return StartupOutcome::Continue;
    };
    install_initialized_state(&data_dir);
    let state = read_state(&data_dir);
    match plan_startup(state.as_ref(), &data_dir, &current_exe, restart_args) {
        RecoveryPlan::Continue => StartupOutcome::Continue,
        RecoveryPlan::MarkHealthAttempted => {
            if let Some(mut state) = state {
                state.health_started = true;
                if let Err(error) = write_state(&data_dir, &state) {
                    logging::warn("updater", &format!("could not record health attempt: {error}"));
                }
            }
            StartupOutcome::Continue
        }
        RecoveryPlan::Apply(command) | RecoveryPlan::Rollback(command) => {
            let mode = command.mode.clone();
            match spawn_helper(&data_dir, &command) {
                Ok(()) => {
                    logging::info(
                        "updater",
                        &format!("spawned update helper in {mode} mode"),
                    );
                    if mode == "rollback" {
                        StartupOutcome::SpawnedRollback
                    } else {
                        StartupOutcome::SpawnedApply
                    }
                }
                Err(error) => {
                    logging::error("updater", &format!("could not spawn update helper: {error}"));
                    StartupOutcome::Continue
                }
            }
        }
    }
}

fn unique_stamp() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

fn spawn_helper(data_dir: &Path, command: &HelperCommand) -> Result<(), String> {
    let helper_dir = updates_dir(data_dir).join("helper");
    fs::create_dir_all(&helper_dir).map_err(|error| error.to_string())?;
    prune_helper_dir(&helper_dir, 4);
    let stamp = unique_stamp();
    let helper_exe = helper_dir.join(format!("Nova-helper-{stamp}.exe"));
    let source = std::env::current_exe().map_err(|error| error.to_string())?;
    fs::copy(&source, &helper_exe).map_err(|error| format!("copy helper: {error}"))?;
    let command_file = helper_dir.join(format!("helper-{stamp}.json"));
    let bytes = serde_json::to_vec_pretty(command).map_err(|error| error.to_string())?;
    fs::write(&command_file, bytes).map_err(|error| error.to_string())?;
    let _child = hidden_command(&helper_exe.to_string_lossy())
        .arg(if command.mode == "rollback" {
            "--rollback-update"
        } else {
            "--apply-update"
        })
        .arg(&command_file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|error| format!("start helper: {error}"))?;
    Ok(())
}

fn prune_helper_dir(dir: &Path, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    files.sort();
    if files.len() <= keep {
        return;
    }
    let overflow = files.len() - keep;
    for path in files.into_iter().take(overflow) {
        let _ = fs::remove_file(path);
    }
}

fn wait_for_process(pid: u32) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        if pid == 0 {
            return Ok(());
        }
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if handle.is_null() {
                return Ok(());
            }
            let result = WaitForSingleObject(handle, 30_000);
            CloseHandle(handle);
            if result != 0 {
                return Err(format!(
                    "timed out waiting for Nova process {pid} to exit"
                ));
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Ok(())
    }
}

pub(crate) fn run_helper(mode: &str, command_file: &Path) -> Result<(), String> {
    let bytes = fs::read(command_file)
        .map_err(|error| format!("read helper command {}: {error}", command_file.display()))?;
    let command: HelperCommand = serde_json::from_slice(&bytes)
        .map_err(|error| format!("parse helper command: {error}"))?;
    wait_for_process(command.wait_pid)?;
    let data_dir = PathBuf::from(&command.data_dir);
    let result = if mode == "rollback" || command.mode == "rollback" {
        rollback_files(&data_dir, &command)
    } else {
        apply_files(&data_dir, &command)
    };
    if let Ok(()) = &result {
        spawn_restarted(&command);
    }
    let _ = fs::remove_file(command_file);
    result
}

fn spawn_restarted(command: &HelperCommand) {
    if let Err(error) = hidden_command(&command.target_exe)
        .args(&command.restart_args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        logging::error("updater", &format!("could not restart Nova: {error}"));
    }
}

pub(crate) fn apply_files(data_dir: &Path, command: &HelperCommand) -> Result<(), String> {
    let target = Path::new(&command.target_exe);
    let staged = Path::new(&command.staged_exe);
    let backup = Path::new(&command.backup_exe);
    if !staged.is_file() {
        return Err("staged update executable is missing".to_owned());
    }
    let new_bytes = fs::read(staged).map_err(|error| format!("read staged update: {error}"))?;
    let old_bytes = fs::read(target).map_err(|error| format!("read current executable: {error}"))?;
    if let Some(parent) = backup.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    crate::platform::fs::atomic_replace_file(backup, &old_bytes)
        .map_err(|error| format!("backup current executable: {error}"))?;
    let mut state = UpdateState {
        phase: "awaiting_health".to_owned(),
        version: command.version.clone(),
        channel: command.channel,
        target_exe: command.target_exe.clone(),
        staged_exe: command.staged_exe.clone(),
        backup_exe: command.backup_exe.clone(),
        previous_version: command.previous_version.clone(),
        health_started: false,
        installed_at: logging::now_iso(),
        failed_versions: read_state(data_dir)
            .map(|state| state.failed_versions)
            .unwrap_or_default(),
    };
    write_state(data_dir, &state)?;
    if let Err(error) = crate::platform::fs::atomic_replace_file(target, &new_bytes) {
        let _ = crate::platform::fs::atomic_replace_file(target, &old_bytes);
        state.phase = "rolled_back".to_owned();
        if !state.failed_versions.contains(&state.version) {
            state.failed_versions.push(state.version.clone());
        }
        let _ = write_state(data_dir, &state);
        return Err(format!("replace executable: {error}"));
    }
    Ok(())
}

pub(crate) fn rollback_files(data_dir: &Path, command: &HelperCommand) -> Result<(), String> {
    let target = Path::new(&command.target_exe);
    let backup = Path::new(&command.backup_exe);
    if !backup.is_file() {
        return Err("previous executable backup is missing".to_owned());
    }
    let old_bytes = fs::read(backup).map_err(|error| format!("read backup: {error}"))?;
    crate::platform::fs::atomic_replace_file(target, &old_bytes)
        .map_err(|error| format!("restore previous executable: {error}"))?;
    let mut state = read_state(data_dir).unwrap_or_else(|| UpdateState {
        phase: "rolled_back".to_owned(),
        version: command.version.clone(),
        channel: command.channel,
        target_exe: command.target_exe.clone(),
        staged_exe: command.staged_exe.clone(),
        backup_exe: command.backup_exe.clone(),
        previous_version: command.previous_version.clone(),
        health_started: false,
        installed_at: String::new(),
        failed_versions: Vec::new(),
    });
    state.phase = "rolled_back".to_owned();
    state.health_started = false;
    if !state.failed_versions.contains(&command.version) {
        state.failed_versions.push(command.version.clone());
    }
    let _ = fs::remove_file(&command.staged_exe);
    write_state(data_dir, &state)?;
    Ok(())
}

pub(crate) fn next_restart_args(args: &[String]) -> Vec<String> {
    args.iter()
        .filter(|arg| {
            !matches!(
                arg.as_str(),
                "--apply-update" | "--rollback-update" | "--new-instance"
            ) && !arg.starts_with("--export-diagnostics")
        })
        .cloned()
        .collect()
}

pub(crate) fn check_for_update(
    data_dir: &Path,
    manifest_url: &str,
    channel: UpdateChannel,
    trusted_keys: &[String],
    target_exe: &Path,
) -> Result<UpdateManifest, String> {
    let manifest = fetch_manifest(manifest_url, channel, trusted_keys)?;
    if !is_newer(&manifest.version, current_version()) {
        return Ok(manifest);
    }
    download_and_stage(data_dir, &manifest, trusted_keys, target_exe)?;
    logging::info(
        "updater",
        &format!("staged update {} from {}", manifest.version, manifest.channel.label()),
    );
    Ok(manifest)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DevelopmentCommit {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DevelopmentOptions {
    pub branch: String,
    pub commit: String,
    pub check: bool,
    pub test: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DevelopmentCheck {
    pub commits: Vec<DevelopmentCommit>,
    pub branches: Vec<String>,
    pub current_branch: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DevelopmentBuildEvent {
    Stage {
        step: u8,
        total: u8,
        label: String,
    },
    Log(String),
    Finished(Result<DevelopmentBuildResult, String>),
    Cancelled,
}

enum DevelopmentUpdateError {
    Cancelled,
    Failed(String),
}

impl DevelopmentUpdateError {
    fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DevelopmentBuildResult {
    pub commit: String,
    pub version: String,
    pub commits: Vec<DevelopmentCommit>,
}

pub(crate) fn default_development_repository() -> String {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let path = Path::new(manifest_dir);
    if path.join("Cargo.toml").is_file() && path.join(".git").exists() {
        manifest_dir.to_owned()
    } else {
        String::new()
    }
}

fn run_git(repo: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = hidden_command("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|error| format!("could not start git: {error}"))?;
    if !output.status.success() {
        let combined = format!(
            "{}{}{}",
            String::from_utf8_lossy(&output.stderr),
            if output.stderr.is_empty() || output.stdout.is_empty() {
                ""
            } else {
                "\n"
            },
            String::from_utf8_lossy(&output.stdout)
        );
        let detail = logging::redact_text(combined.trim());
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            if detail.is_empty() {
                "no diagnostic output"
            } else {
                detail.as_str()
            }
        ));
    }
    Ok(output.stdout)
}

fn cargo_package_field(manifest: &str, field: &str) -> Option<String> {
    let mut in_package = false;
    for raw_line in manifest.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != field {
            continue;
        }
        let value = value.trim();
        if let Some(rest) = value.strip_prefix('"')
            && let Some((parsed, _)) = rest.split_once('"')
        {
            return Some(parsed.to_owned());
        }
    }
    None
}

fn validate_development_repository(repo: &Path) -> Result<(), String> {
    if !repo.is_dir() {
        return Err(format!(
            "Nova source repository not found at {}; set it in Settings > Diagnostics & updates",
            repo.display()
        ));
    }
    let inside = run_git(repo, &["rev-parse", "--is-inside-work-tree"])?;
    if String::from_utf8_lossy(&inside).trim() != "true" {
        return Err(format!("{} is not a Git working tree", repo.display()));
    }
    let manifest = fs::read_to_string(repo.join("Cargo.toml")).map_err(|error| {
        format!(
            "{} is not the Nova source repository (Cargo.toml missing: {error})",
            repo.display()
        )
    })?;
    if cargo_package_field(&manifest, "name").as_deref() != Some("Nova") {
        return Err(format!(
            "{} is not the Nova source repository (Cargo.toml package is not Nova)",
            repo.display()
        ));
    }
    Ok(())
}

fn resolve_development_upstream(repo: &Path) -> Result<String, String> {
    if let Ok(bytes) = run_git(
        repo,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    ) {
        let upstream = String::from_utf8_lossy(&bytes).trim().to_owned();
        if upstream.contains('/') && upstream != "@{u}" {
            return Ok(upstream);
        }
    }
    for candidate in ["origin/main", "origin/master"] {
        if run_git(repo, &["rev-parse", "--verify", "--quiet", candidate]).is_ok() {
            return Ok(candidate.to_owned());
        }
    }
    Err("Nova source repository has no upstream branch (expected origin/main)".to_owned())
}

fn default_development_remote(repo: &Path) -> String {
    resolve_development_upstream(repo)
        .ok()
        .and_then(|upstream| upstream.split_once('/').map(|(remote, _)| remote.to_owned()))
        .filter(|remote| !remote.trim().is_empty())
        .unwrap_or_else(|| "origin".to_owned())
}

fn branch_upstream(repo: &Path, branch: &str) -> Option<String> {
    let spec = format!("{branch}@{{u}}");
    let bytes = run_git(
        repo,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", &spec],
    )
    .ok()?;
    let upstream = String::from_utf8_lossy(&bytes).trim().to_owned();
    (upstream.contains('/') && !upstream.contains("@{u}")).then_some(upstream)
}

fn development_fetch_remote(repo: &Path, branch: &str) -> String {
    let branch = branch.trim();
    if !branch.is_empty()
        && let Some(upstream) = branch_upstream(repo, branch)
        && let Some((remote, _)) = upstream.split_once('/')
        && !remote.trim().is_empty()
    {
        return remote.to_owned();
    }
    default_development_remote(repo)
}

fn current_development_branch(repo: &Path) -> String {
    run_git(repo, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .unwrap_or_default()
}

fn list_development_branches(repo: &Path) -> Vec<String> {
    run_git(
        repo,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )
    .map(|bytes| {
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

fn git_ref_exists(repo: &Path, full_ref: &str) -> bool {
    run_git(repo, &["show-ref", "--verify", "--quiet", full_ref]).is_ok()
}

fn validate_development_ref(value: &str, kind: &str) -> Result<(), String> {
    if value.starts_with('-')
        || value.contains('\0')
        || value.contains('\n')
        || value.contains('\r')
    {
        return Err(format!("invalid development {kind} `{value}`"));
    }
    Ok(())
}

fn parse_development_commits(bytes: &[u8]) -> Vec<DevelopmentCommit> {
    let text = String::from_utf8_lossy(bytes);
    let mut commits = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let mut fields = line.split('\u{1f}');
        let Some(hash) = fields.next().map(str::trim) else {
            continue;
        };
        if hash.len() < 7 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let short_hash = fields
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| hash.chars().take(7).collect());
        let subject = fields.next().unwrap_or_default().trim().to_owned();
        let author = fields.next().unwrap_or_default().trim().to_owned();
        let date = fields.next().unwrap_or_default().trim().to_owned();
        commits.push(DevelopmentCommit {
            hash: hash.to_owned(),
            short_hash,
            subject,
            author,
            date,
        });
    }
    commits
}

fn development_commits_since_head(
    repo: &Path,
    target_ref: &str,
) -> Result<Vec<DevelopmentCommit>, String> {
    let range = format!("HEAD..{target_ref}");
    let log = run_git(
        repo,
        &[
            "log",
            "--format=%H%x1f%h%x1f%s%x1f%an%x1f%cI",
            "--max-count=50",
            &range,
        ],
    )?;
    Ok(parse_development_commits(&log))
}

fn development_check_target(
    repo: &Path,
    branch: &str,
    remote: &str,
) -> Result<(String, String), String> {
    if branch.is_empty() {
        let upstream = resolve_development_upstream(repo)?;
        return Ok((upstream.clone(), upstream));
    }
    validate_development_ref(branch, "branch")?;
    if git_ref_exists(repo, &format!("refs/heads/{branch}")) {
        let upstream = branch_upstream(repo, branch).unwrap_or_else(|| branch.to_owned());
        let label = if upstream == branch {
            branch.to_owned()
        } else {
            format!("{branch} ({upstream})")
        };
        return Ok((upstream, label));
    }
    let remote_ref = format!("{remote}/{branch}");
    if git_ref_exists(repo, &format!("refs/remotes/{remote_ref}")) {
        return Ok((remote_ref.clone(), remote_ref));
    }
    Err(format!(
        "Development branch `{branch}` was not found locally or on {remote}"
    ))
}

pub(crate) fn check_development_commits_with_options(
    repo: &Path,
    options: &DevelopmentOptions,
) -> Result<DevelopmentCheck, String> {
    validate_development_repository(repo)?;
    let branch = options.branch.trim();
    let remote = development_fetch_remote(repo, branch);
    run_git(repo, &["fetch", "--quiet", &remote])?;
    let current_branch = current_development_branch(repo);
    let branches = list_development_branches(repo);
    let (target_ref, target) = development_check_target(repo, branch, &remote)?;
    let commits = development_commits_since_head(repo, &target_ref)?;
    Ok(DevelopmentCheck {
        commits,
        branches,
        current_branch,
        target,
    })
}

fn validate_clean_development_repository(repo: &Path) -> Result<(), String> {
    let status = run_git(repo, &["status", "--porcelain", "--untracked-files=no"])?;
    if String::from_utf8_lossy(&status).trim().is_empty() {
        Ok(())
    } else {
        Err(
            "The Nova source repository has uncommitted changes; commit or stash them before adding development commits"
                .to_owned(),
        )
    }
}

fn merge_development_upstream(repo: &Path) -> Result<(), String> {
    let upstream = resolve_development_upstream(repo)?;
    run_git(repo, &["merge", "--ff-only", &upstream])?;
    Ok(())
}

fn lookup_development_commit(repo: &Path, spec: &str) -> Option<String> {
    let expanded = format!("{spec}^{{commit}}");
    let bytes = run_git(repo, &["rev-parse", "--verify", "--quiet", &expanded]).ok()?;
    let hash = String::from_utf8_lossy(&bytes).trim().to_owned();
    (!hash.is_empty()).then_some(hash)
}

fn resolve_development_commit(repo: &Path, remote: &str, spec: &str) -> Result<String, String> {
    let fetch_error = run_git(repo, &["fetch", "--quiet", remote]).err();
    if let Some(hash) = lookup_development_commit(repo, spec) {
        return Ok(hash);
    }
    match fetch_error {
        Some(error) => Err(format!(
            "Could not resolve development commit `{spec}`: {error}"
        )),
        None => Err(format!("Could not resolve development commit `{spec}`")),
    }
}

fn checkout_development_commit(repo: &Path, full_hash: &str) -> Result<(), String> {
    let current = String::from_utf8_lossy(&run_git(repo, &["rev-parse", "HEAD"])?)
        .trim()
        .to_owned();
    if current.eq_ignore_ascii_case(full_hash) {
        return Ok(());
    }
    run_git(repo, &["switch", "--quiet", "--detach", full_hash])?;
    Ok(())
}

fn sync_development_target(
    repo: &Path,
    options: &DevelopmentOptions,
) -> Result<Vec<DevelopmentCommit>, String> {
    let branch = options.branch.trim();
    let commit = options.commit.trim();
    if !commit.is_empty() {
        validate_development_ref(commit, "commit or ref")?;
        let remote = default_development_remote(repo);
        let full_hash = resolve_development_commit(repo, &remote, commit)?;
        checkout_development_commit(repo, &full_hash)?;
        return Ok(Vec::new());
    }
    if branch.is_empty() {
        let remote = development_fetch_remote(repo, "");
        run_git(repo, &["fetch", "--quiet", &remote])?;
        let upstream = resolve_development_upstream(repo)?;
        let commits = development_commits_since_head(repo, &upstream)?;
        merge_development_upstream(repo)?;
        return Ok(commits);
    }
    validate_development_ref(branch, "branch")?;
    let local_exists = git_ref_exists(repo, &format!("refs/heads/{branch}"));
    let remote = development_fetch_remote(repo, branch);
    run_git(repo, &["fetch", "--quiet", &remote])?;
    if local_exists && git_ref_exists(repo, &format!("refs/heads/{branch}")) {
        run_git(repo, &["switch", "--quiet", branch])?;
        let upstream = branch_upstream(repo, branch).unwrap_or_else(|| branch.to_owned());
        let commits = development_commits_since_head(repo, &upstream)?;
        if upstream != branch {
            run_git(repo, &["merge", "--ff-only", &upstream])?;
        }
        return Ok(commits);
    }
    let remote_ref = format!("{remote}/{branch}");
    if !git_ref_exists(repo, &format!("refs/remotes/{remote_ref}")) {
        return Err(format!(
            "Development branch `{branch}` was not found locally or on {remote}; fetch or push it first"
        ));
    }
    let commits = development_commits_since_head(repo, &remote_ref)?;
    run_git(
        repo,
        &["switch", "--quiet", "-c", branch, "--track", &remote_ref],
    )?;
    Ok(commits)
}

fn development_head(repo: &Path) -> Result<(String, String, String), String> {
    let full = String::from_utf8_lossy(&run_git(repo, &["rev-parse", "HEAD"])?)
        .trim()
        .to_owned();
    let short = String::from_utf8_lossy(&run_git(repo, &["rev-parse", "--short", "HEAD"])?)
        .trim()
        .to_owned();
    let timestamp = String::from_utf8_lossy(&run_git(
        repo,
        &["show", "-s", "--format=%ct", "HEAD"],
    )?)
    .trim()
    .to_owned();
    if full.is_empty() || short.is_empty() || timestamp.is_empty() {
        return Err("Could not resolve the Nova source repository HEAD".to_owned());
    }
    Ok((full, short, timestamp))
}

fn cargo_executable() -> String {
    let exe_name = if cfg!(windows) { "cargo.exe" } else { "cargo" };
    for variable in ["NOVA_CARGO", "CARGO"] {
        if let Some(value) = std::env::var_os(variable) {
            let path = PathBuf::from(&value);
            if path.is_file() {
                return path.to_string_lossy().into_owned();
            }
        }
    }
    if let Some(home) = std::env::var_os("CARGO_HOME") {
        let candidate = Path::new(&home).join("bin").join(exe_name);
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    if let Some(profile) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let candidate = Path::new(&profile)
            .join(".cargo")
            .join("bin")
            .join(exe_name);
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    "cargo".to_owned()
}

fn cargo_target_directory(repo: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(value) if !value.is_empty() => {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                repo.join(path)
            }
        }
        _ => repo.join("target"),
    }
}

fn same_file_location(left: &Path, right: &Path) -> bool {
    if let (Ok(left), Ok(right)) = (fs::canonicalize(left), fs::canonicalize(right)) {
        return left == right;
    }
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn truncate_command_output(text: &str) -> String {
    let text = logging::redact_text(text);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "no diagnostic output".to_owned();
    }
    let count = trimmed.chars().count();
    if count <= 2000 {
        trimmed.to_owned()
    } else {
        trimmed.chars().skip(count - 2000).collect()
    }
}

fn development_target_directory(repo: &Path, data_dir: &Path, target_exe: &Path) -> PathBuf {
    let exe_name = format!("Nova{}", std::env::consts::EXE_SUFFIX);
    let target_dir = cargo_target_directory(repo);
    let built = target_dir.join("release").join(&exe_name);
    if same_file_location(&built, target_exe) {
        updates_dir(data_dir).join("development-target")
    } else {
        target_dir
    }
}

fn emit_development(
    sender: Option<&Sender<DevelopmentBuildEvent>>,
    event: DevelopmentBuildEvent,
) {
    if let Some(sender) = sender {
        let _ = sender.send(event);
    }
}

fn append_captured_output(capture: &Mutex<String>, line: &str) {
    const MAX_CAPTURE_BYTES: usize = 64 * 1024;
    let mut buffer = capture
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if !buffer.is_empty() {
        buffer.push('\n');
    }
    buffer.push_str(line);
    if buffer.len() > MAX_CAPTURE_BYTES {
        let overflow = buffer.len() - MAX_CAPTURE_BYTES;
        let mut cut = overflow;
        while cut < buffer.len() && !buffer.is_char_boundary(cut) {
            cut += 1;
        }
        buffer.drain(..cut);
    }
}

fn spawn_development_reader<R: Read + Send + 'static>(
    reader: R,
    sender: Option<Sender<DevelopmentBuildEvent>>,
    capture: Arc<Mutex<String>>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&buffer);
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                continue;
            }
            let redacted = logging::redact_text(line);
            append_captured_output(&capture, &redacted);
            if let Some(sender) = &sender {
                let mut display = redacted;
                if display.chars().count() > 2000 {
                    display = display.chars().take(2000).collect();
                    display.push_str("...");
                }
                let _ = sender.send(DevelopmentBuildEvent::Log(display));
            }
        }
    })
}

fn terminate_development_child(child: &mut Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = hidden_command("taskkill")
            .args(["/PID", &pid, "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_cargo_step(
    repo: &Path,
    target_dir: &Path,
    args: &[&str],
    label: &str,
    cancel: &AtomicBool,
    sender: Option<&Sender<DevelopmentBuildEvent>>,
) -> Result<(), DevelopmentUpdateError> {
    let cargo = cargo_executable();
    fs::create_dir_all(target_dir).map_err(|error| {
        DevelopmentUpdateError::failed(format!(
            "could not create Cargo target directory: {error}"
        ))
    })?;
    emit_development(
        sender,
        DevelopmentBuildEvent::Log(format!("$ cargo {}", args.join(" "))),
    );
    let mut command = hidden_command(&cargo);
    command
        .current_dir(repo)
        .args(args)
        .env("CARGO_TARGET_DIR", target_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| {
        DevelopmentUpdateError::failed(format!("could not start Cargo ({cargo}): {error}"))
    })?;
    let capture = Arc::new(Mutex::new(String::new()));
    let stdout_reader = child
        .stdout
        .take()
        .map(|reader| spawn_development_reader(reader, sender.cloned(), Arc::clone(&capture)));
    let stderr_reader = child
        .stderr
        .take()
        .map(|reader| spawn_development_reader(reader, sender.cloned(), Arc::clone(&capture)));
    let outcome: Option<std::io::Result<ExitStatus>> = loop {
        if cancel.load(Ordering::SeqCst) {
            terminate_development_child(&mut child);
            break None;
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(Ok(status)),
            Ok(None) => thread::sleep(Duration::from_millis(75)),
            Err(error) => {
                terminate_development_child(&mut child);
                break Some(Err(error));
            }
        }
    };
    if outcome.is_none() {
        return Err(DevelopmentUpdateError::Cancelled);
    }
    if let Some(reader) = stdout_reader {
        let _ = reader.join();
    }
    if let Some(reader) = stderr_reader {
        let _ = reader.join();
    }
    let status = outcome
        .expect("checked above")
        .map_err(|error| DevelopmentUpdateError::failed(format!("could not monitor {label}: {error}")))?;
    if status.success() {
        return Ok(());
    }
    let captured = capture
        .lock()
        .map(|buffer| buffer.clone())
        .unwrap_or_default();
    Err(DevelopmentUpdateError::failed(format!(
        "{label} failed: {}",
        truncate_command_output(&captured)
    )))
}

fn build_development_executable_streaming(
    repo: &Path,
    target_dir: &Path,
    cancel: &AtomicBool,
    sender: Option<&Sender<DevelopmentBuildEvent>>,
) -> Result<PathBuf, DevelopmentUpdateError> {
    let exe_name = format!("Nova{}", std::env::consts::EXE_SUFFIX);
    let built = target_dir.join("release").join(&exe_name);
    run_cargo_step(
        repo,
        target_dir,
        &["build", "--locked", "--release"],
        "cargo build",
        cancel,
        sender,
    )?;
    if !built.is_file() {
        return Err(DevelopmentUpdateError::failed(format!(
            "cargo build did not produce {}",
            built.display()
        )));
    }
    Ok(built)
}

pub(crate) fn stage_development_build(
    data_dir: &Path,
    package_file: &Path,
    target_exe: &Path,
    version: &str,
) -> Result<UpdateState, String> {
    let version = version.trim();
    if parse_version(version).is_none() {
        return Err(format!("invalid development build version `{version}`"));
    }
    let bytes = fs::read(package_file)
        .map_err(|error| format!("could not read built executable: {error}"))?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_PACKAGE_BYTES {
        return Err(format!(
            "built executable size {} is outside the allowed range",
            bytes.len()
        ));
    }
    let staged = staged_path(data_dir);
    if let Some(parent) = staged.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    crate::platform::fs::atomic_replace_file(&staged, &bytes)
        .map_err(|error| format!("could not stage development build: {error}"))?;
    let previous_state = read_state(data_dir);
    let previous = previous_state
        .as_ref()
        .map(|state| state.previous_version.clone())
        .filter(|version| !version.is_empty())
        .unwrap_or_default();
    let state = UpdateState {
        phase: "staged".to_owned(),
        version: version.to_owned(),
        channel: UpdateChannel::Development,
        target_exe: target_exe.to_string_lossy().into_owned(),
        staged_exe: staged.to_string_lossy().into_owned(),
        backup_exe: backup_path(data_dir, target_exe)
            .to_string_lossy()
            .into_owned(),
        previous_version: previous,
        health_started: false,
        installed_at: String::new(),
        failed_versions: previous_state
            .map(|state| state.failed_versions)
            .unwrap_or_default(),
    };
    write_state(data_dir, &state)?;
    Ok(state)
}

pub(crate) fn stage_development_rollback(
    data_dir: &Path,
    target_exe: &Path,
) -> Result<UpdateState, String> {
    let backup = backup_path(data_dir, target_exe);
    if !backup.is_file() {
        return Err("No previous Nova executable is available to restore".to_owned());
    }
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let version = format!("{}-rollback.{timestamp}", current_version());
    let state = stage_development_build(data_dir, &backup, target_exe, &version)?;
    logging::info("updater", "staged previous Nova executable for rollback");
    Ok(state)
}

fn apply_development_update_streaming(
    data_dir: &Path,
    repo: &Path,
    target_exe: &Path,
    options: &DevelopmentOptions,
    sender: Option<&Sender<DevelopmentBuildEvent>>,
    cancel: &AtomicBool,
) -> Result<DevelopmentBuildResult, DevelopmentUpdateError> {
    let total = 4u8 + u8::from(options.check) + u8::from(options.test);
    let mut step = 0u8;
    let mut stage = |label: String| {
        step = step.saturating_add(1);
        emit_development(
            sender,
            DevelopmentBuildEvent::Stage { step, total, label },
        );
    };
    if cancel.load(Ordering::SeqCst) {
        return Err(DevelopmentUpdateError::Cancelled);
    }
    stage("Preparing Nova source repository".to_owned());
    validate_development_repository(repo).map_err(DevelopmentUpdateError::Failed)?;
    validate_clean_development_repository(repo).map_err(DevelopmentUpdateError::Failed)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(DevelopmentUpdateError::Cancelled);
    }
    let branch = options.branch.trim();
    let commit = options.commit.trim();
    if !commit.is_empty() {
        stage(format!("Checking out commit or ref {commit}"));
    } else if !branch.is_empty() {
        stage(format!("Checking out and fast-forwarding branch {branch}"));
    } else {
        stage("Fast-forwarding current branch from upstream".to_owned());
    }
    let commits = sync_development_target(repo, options).map_err(DevelopmentUpdateError::Failed)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(DevelopmentUpdateError::Cancelled);
    }
    let (full_hash, short_hash, timestamp) =
        development_head(repo).map_err(DevelopmentUpdateError::Failed)?;
    let manifest = fs::read_to_string(repo.join("Cargo.toml"))
        .map_err(|error| DevelopmentUpdateError::failed(format!("could not read Nova Cargo.toml: {error}")))?;
    let base_version = cargo_package_field(&manifest, "version")
        .unwrap_or_else(|| current_version().to_owned());
    let version = format!("{base_version}-dev.{timestamp}.{short_hash}");
    let target_dir = development_target_directory(repo, data_dir, target_exe);
    if options.check {
        if cancel.load(Ordering::SeqCst) {
            return Err(DevelopmentUpdateError::Cancelled);
        }
        stage("Running cargo check --locked".to_owned());
        run_cargo_step(
            repo,
            &target_dir,
            &["check", "--locked"],
            "cargo check",
            cancel,
            sender,
        )?;
    }
    if options.test {
        if cancel.load(Ordering::SeqCst) {
            return Err(DevelopmentUpdateError::Cancelled);
        }
        stage("Running cargo test --locked".to_owned());
        run_cargo_step(
            repo,
            &target_dir,
            &["test", "--locked"],
            "cargo test",
            cancel,
            sender,
        )?;
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(DevelopmentUpdateError::Cancelled);
    }
    stage("Building release executable (cargo build --locked --release)".to_owned());
    let built = build_development_executable_streaming(repo, &target_dir, cancel, sender)?;
    if cancel.load(Ordering::SeqCst) {
        return Err(DevelopmentUpdateError::Cancelled);
    }
    stage("Staging development executable".to_owned());
    stage_development_build(data_dir, &built, target_exe, &version)
        .map_err(DevelopmentUpdateError::Failed)?;
    logging::info(
        "updater",
        &format!("staged development build {version} from commit {full_hash}"),
    );
    Ok(DevelopmentBuildResult {
        commit: short_hash,
        version,
        commits,
    })
}

pub(crate) fn run_development_update(
    data_dir: &Path,
    repo: &Path,
    target_exe: &Path,
    options: &DevelopmentOptions,
    cancel: Arc<AtomicBool>,
    sender: Sender<DevelopmentBuildEvent>,
) {
    match apply_development_update_streaming(
        data_dir,
        repo,
        target_exe,
        options,
        Some(&sender),
        cancel.as_ref(),
    ) {
        Ok(build) => {
            let _ = sender.send(DevelopmentBuildEvent::Finished(Ok(build)));
        }
        Err(DevelopmentUpdateError::Cancelled) => {
            let _ = sender.send(DevelopmentBuildEvent::Cancelled);
        }
        Err(DevelopmentUpdateError::Failed(error)) => {
            let _ = sender.send(DevelopmentBuildEvent::Finished(Err(error)));
        }
    }
}

pub(crate) fn parse_trusted_keys_file(path: &Path) -> Result<Vec<String>, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("parse trusted keys: {error}"))?;
    let mut keys = Vec::new();
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                if let Some(key) = item.as_str() {
                    keys.push(key.to_owned());
                }
            }
        }
        serde_json::Value::String(key) => keys.push(key),
        serde_json::Value::Object(map) => {
            if let Some(entries) = map.get("keys").and_then(|value| value.as_object()) {
                for entry in entries.values() {
                    if let Some(key) = entry.get("public_key").and_then(|value| value.as_str()) {
                        keys.push(key.to_owned());
                    }
                }
            } else if let Some(key) = map.get("public_key").and_then(|value| value.as_str()) {
                keys.push(key.to_owned());
            }
        }
        _ => return Err("unsupported trusted keys format".to_owned()),
    }
    if keys.is_empty() {
        return Err("trusted keys file did not contain any public keys".to_owned());
    }
    Ok(keys)
}

pub(crate) fn run_cli(args: &[String]) -> Result<String, String> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(
            "usage: Nova update <keygen|sign|verify|check> ...".to_owned(),
        );
    };
    match command {
        "keygen" => {
            let mut out = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--out" => {
                        index += 1;
                        out = Some(PathBuf::from(
                            args.get(index).ok_or("--out requires a path")?,
                        ));
                    }
                    other => return Err(format!("unknown keygen option: {other}")),
                }
                index += 1;
            }
            let (private, public, key_id) = signature::generate_identity()?;
            let text = format!(
                "private_key={private}\npublic_key={public}\nkey_id={key_id}\n"
            );
            if let Some(out) = out {
                if let Some(parent) = out.parent().filter(|path| !path.as_os_str().is_empty()) {
                    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                fs::write(&out, &text).map_err(|error| error.to_string())?;
                Ok(format!("Wrote update signing key to {} (key id {key_id})", out.display()))
            } else {
                Ok(text)
            }
        }
        "sign" => {
            let mut manifest_path: Option<PathBuf> = None;
            let mut key_path: Option<PathBuf> = None;
            let mut package_path: Option<PathBuf> = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--key" => {
                        index += 1;
                        key_path = Some(PathBuf::from(args.get(index).ok_or("--key requires a path")?));
                    }
                    "--package" => {
                        index += 1;
                        package_path = Some(PathBuf::from(
                            args.get(index).ok_or("--package requires a path")?,
                        ));
                    }
                    other if !other.starts_with('-') && manifest_path.is_none() => {
                        manifest_path = Some(PathBuf::from(other));
                    }
                    other => return Err(format!("unknown sign option: {other}")),
                }
                index += 1;
            }
            let manifest_path = manifest_path.ok_or("sign requires a manifest path")?;
            let key_path = key_path.ok_or("sign requires --key <file>")?;
            let key_text = fs::read_to_string(&key_path).map_err(|error| error.to_string())?;
            let private = parse_private_key_file(&key_text)?;
            let mut manifest: UpdateManifest = serde_json::from_slice(
                &fs::read(&manifest_path).map_err(|error| error.to_string())?,
            )
            .map_err(|error| format!("parse manifest: {error}"))?;
            if let Some(package_path) = package_path {
                let metadata = fs::metadata(&package_path).map_err(|error| error.to_string())?;
                manifest.size = metadata.len();
                manifest.sha256 = file_sha256(&package_path)?;
            }
            sign_manifest(&mut manifest, &private)?;
            let bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
            fs::write(&manifest_path, bytes).map_err(|error| error.to_string())?;
            Ok(format!(
                "Signed update manifest {} with key {}",
                manifest_path.display(),
                manifest.key_id
            ))
        }
        "verify" => {
            let mut manifest_path: Option<PathBuf> = None;
            let mut keys_path: Option<PathBuf> = None;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--trusted-keys" => {
                        index += 1;
                        keys_path = Some(PathBuf::from(
                            args.get(index).ok_or("--trusted-keys requires a path")?,
                        ));
                    }
                    other if !other.starts_with('-') && manifest_path.is_none() => {
                        manifest_path = Some(PathBuf::from(other));
                    }
                    other => return Err(format!("unknown verify option: {other}")),
                }
                index += 1;
            }
            let manifest_path = manifest_path.ok_or("verify requires a manifest path")?;
            let keys_path = keys_path.ok_or("verify requires --trusted-keys <file>")?;
            let trusted = parse_trusted_keys_file(&keys_path)?;
            let manifest: UpdateManifest = serde_json::from_slice(
                &fs::read(&manifest_path).map_err(|error| error.to_string())?,
            )
            .map_err(|error| format!("parse manifest: {error}"))?;
            let key_id = verify_manifest(&manifest, &trusted)?;
            Ok(format!(
                "Verified Nova {} ({}) from {} with key {} (newer than current: {})",
                manifest.version,
                manifest.channel.label(),
                manifest.url,
                key_id,
                is_newer(&manifest.version, current_version())
            ))
        }
        "check" => {
            let mut url: Option<String> = None;
            let mut keys_path: Option<PathBuf> = None;
            let mut channel = UpdateChannel::Stable;
            let mut index = 1;
            while index < args.len() {
                match args[index].as_str() {
                    "--trusted-keys" => {
                        index += 1;
                        keys_path = Some(PathBuf::from(
                            args.get(index).ok_or("--trusted-keys requires a path")?,
                        ));
                    }
                    "--channel" => {
                        index += 1;
                        let value = args
                            .get(index)
                            .ok_or("--channel requires stable, beta, or development")?;
                        channel = UpdateChannel::parse(value).ok_or_else(|| {
                            "--channel requires stable, beta, or development".to_owned()
                        })?;
                    }
                    other if !other.starts_with('-') && url.is_none() => {
                        url = Some(other.to_owned());
                    }
                    other => return Err(format!("unknown check option: {other}")),
                }
                index += 1;
            }
            let url = url.ok_or("check requires a manifest URL")?;
            let keys_path = keys_path.ok_or("check requires --trusted-keys <file>")?;
            let trusted = parse_trusted_keys_file(&keys_path)?;
            let manifest = fetch_manifest(&url, channel, &trusted)?;
            Ok(format!(
                "Verified manifest for Nova {} ({}); current version {}; update available: {}",
                manifest.version,
                manifest.channel.label(),
                current_version(),
                is_newer(&manifest.version, current_version())
            ))
        }
        "-h" | "--help" | "help" => Ok(
            "Usage: Nova update keygen [--out key.txt]\n       Nova update sign <manifest.json> --key key.txt [--package Nova.exe]\n       Nova update verify <manifest.json> --trusted-keys keys.json\n       Nova update check <manifest-url> --trusted-keys keys.json [--channel stable|beta|development]"
                .to_owned(),
        ),
        other => Err(format!("unknown update subcommand: {other}")),
    }
}

fn parse_private_key_file(text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.starts_with(signature::PRIVATE_KEY_PREFIX) {
        return Ok(trimmed.to_owned());
    }
    for line in text.lines() {
        if let Some(value) = line.trim().strip_prefix("private_key=") {
            return Ok(value.trim().to_owned());
        }
    }
    Err("could not find private key in key file".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova-updater-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn trusted_key_for(private: &str) -> String {
        signature::public_key_for_private(private).unwrap()
    }

    fn sign_with(manifest: &mut UpdateManifest, private: &str) {
        sign_manifest(manifest, private).unwrap();
    }

    #[test]
    fn manifest_signature_verification_rejects_tampering_and_untrusted_keys() {
        let (private, public, key_id) = signature::generate_identity().unwrap();
        let other = signature::generate_identity().unwrap().1;
        let mut manifest = UpdateManifest {
            version: "0.11.0".to_owned(),
            channel: UpdateChannel::Beta,
            notes: "notes".to_owned(),
            url: "https://example.com/Nova.exe".to_owned(),
            sha256: "a".repeat(64),
            size: 100,
            signature: String::new(),
            key_id: String::new(),
            public_key: String::new(),
        };
        sign_with(&mut manifest, &private);
        assert_eq!(manifest.key_id, key_id);
        assert_eq!(verify_manifest(&manifest, &[public.clone()]).unwrap(), key_id);
        assert!(verify_manifest(&manifest, &[other]).is_err());
        manifest.notes = "tampered".to_owned();
        assert!(verify_manifest(&manifest, &[public]).is_err());
        assert!(verify_manifest(&manifest, &[]).is_err());
        let mut insecure = manifest.clone();
        insecure.url = "http://example.com/Nova.exe".to_owned();
        assert!(verify_manifest(&insecure, &[trusted_key_for(&private)]).is_err());
    }

    #[test]
    fn version_ordering_handles_prerelease_versions() {
        assert!(is_newer("1.0.0", "0.10.0"));
        assert!(is_newer("1.0.0", "1.0.0-beta.1"));
        assert!(!is_newer("1.0.0-beta.1", "1.0.0"));
        assert!(is_newer("1.0.0-beta.2", "1.0.0-beta.1"));
        assert!(!is_newer("not-a-version", "1.0.0"));
        assert!(!is_newer("1.0.0", "1.0.0"));
    }

    #[test]
    fn stage_apply_and_health_cycle_swaps_executable_and_keeps_backup() {
        let dir = temp_dir("apply");
        let install = dir.join("install");
        fs::create_dir_all(&install).unwrap();
        let target = install.join("Nova.exe");
        fs::write(&target, b"old-binary").unwrap();
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        let (private, _, _) = signature::generate_identity().unwrap();
        let new_bytes = b"new-binary-v2".to_vec();
        let mut manifest = UpdateManifest {
            version: "9.9.0".to_owned(),
            channel: UpdateChannel::Stable,
            notes: String::new(),
            url: "https://example.com/Nova.exe".to_owned(),
            sha256: signature::encode_hex(&Sha256::digest(&new_bytes)),
            size: new_bytes.len() as u64,
            signature: String::new(),
            key_id: String::new(),
            public_key: String::new(),
        };
        sign_with(&mut manifest, &private);
        let package = dir.join("download.exe");
        fs::write(&package, &new_bytes).unwrap();
        let state = stage_package_file(&data, &manifest, &package, &target).unwrap();
        assert_eq!(state.phase, "staged");

        let plan = plan_startup(read_state(&data).as_ref(), &data, &target, &[]);
        let RecoveryPlan::Apply(command) = plan else {
            panic!("expected apply plan, got {plan:?}");
        };
        apply_files(&data, &command).unwrap();
        assert_eq!(fs::read(&target).unwrap(), new_bytes);
        assert_eq!(fs::read(&command.backup_exe).unwrap(), b"old-binary");
        let state = read_state(&data).unwrap();
        assert_eq!(state.phase, "awaiting_health");
        assert!(!state.health_started);

        // First startup of the new version records an attempt and continues.
        assert_eq!(
            plan_startup(Some(&state), &data, &target, &[]),
            RecoveryPlan::MarkHealthAttempted
        );
        let mut attempted = state.clone();
        attempted.health_started = true;
        assert!(matches!(
            plan_startup(Some(&attempted), &data, &target, &[]),
            RecoveryPlan::Rollback(_)
        ));
        mark_healthy(&data).unwrap();
        assert_eq!(read_state(&data).unwrap().phase, "healthy");
        assert!(matches!(
            plan_startup(read_state(&data).as_ref(), &data, &target, &[]),
            RecoveryPlan::Continue
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_health_rolls_back_to_previous_executable_and_blocks_retry() {
        let dir = temp_dir("rollback");
        let target = dir.join("Nova.exe");
        fs::write(&target, b"old-binary").unwrap();
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        let backup = backup_path(&data, &target);
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        fs::write(&backup, b"old-binary").unwrap();
        let staged = staged_path(&data);
        fs::create_dir_all(staged.parent().unwrap()).unwrap();
        fs::write(&staged, b"broken-new-binary").unwrap();
        fs::write(&target, b"broken-new-binary").unwrap();
        let state = UpdateState {
            phase: "awaiting_health".to_owned(),
            version: "9.9.1".to_owned(),
            channel: UpdateChannel::Stable,
            target_exe: target.to_string_lossy().into_owned(),
            staged_exe: staged.to_string_lossy().into_owned(),
            backup_exe: backup.to_string_lossy().into_owned(),
            previous_version: "0.10.0".to_owned(),
            health_started: true,
            installed_at: String::new(),
            failed_versions: Vec::new(),
        };
        write_state(&data, &state).unwrap();
        let plan = plan_startup(Some(&state), &data, &target, &[]);
        let RecoveryPlan::Rollback(command) = plan else {
            panic!("expected rollback");
        };
        rollback_files(&data, &command).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"old-binary");
        let after = read_state(&data).unwrap();
        assert_eq!(after.phase, "rolled_back");
        assert!(after.failed_versions.contains(&"9.9.1".to_owned()));
        assert!(!staged.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn github_release_selection_filters_channel_and_orders_versions() {
        let releases = vec![
            GitHubRelease {
                tag_name: "v1.0.0-rc.1".to_owned(),
                prerelease: true,
                draft: false,
                body: String::new(),
                assets: Vec::new(),
            },
            GitHubRelease {
                tag_name: "v0.9.0".to_owned(),
                prerelease: false,
                draft: false,
                body: String::new(),
                assets: Vec::new(),
            },
            GitHubRelease {
                tag_name: "v2.0.0".to_owned(),
                prerelease: false,
                draft: true,
                body: String::new(),
                assets: Vec::new(),
            },
            GitHubRelease {
                tag_name: "v1.1.0-beta.2".to_owned(),
                prerelease: true,
                draft: false,
                body: String::new(),
                assets: Vec::new(),
            },
        ];
        let (stable, stable_version) = select_github_release(&releases, UpdateChannel::Stable).unwrap();
        assert_eq!(stable_version, "0.9.0");
        assert_eq!(stable.tag_name, "v0.9.0");
        let (beta, beta_version) = select_github_release(&releases, UpdateChannel::Beta).unwrap();
        assert_eq!(beta_version, "1.1.0-beta.2");
        assert_eq!(beta.tag_name, "v1.1.0-beta.2");
        let prerelease_only = vec![
            GitHubRelease {
                tag_name: "v1.0.0-rc.1".to_owned(),
                prerelease: true,
                draft: false,
                body: String::new(),
                assets: Vec::new(),
            },
            GitHubRelease {
                tag_name: "v1.0.0-rc.2".to_owned(),
                prerelease: true,
                draft: false,
                body: String::new(),
                assets: Vec::new(),
            },
        ];
        let (fallback, fallback_version) =
            select_github_release(&prerelease_only, UpdateChannel::Stable).unwrap();
        assert_eq!(fallback_version, "1.0.0-rc.2");
        assert_eq!(fallback.tag_name, "v1.0.0-rc.2");
    }

    #[test]
    fn github_releases_feed_parser_selects_channels_and_synthesizes_download_urls() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1/v1.2.0</id>
    <link rel="alternate" type="text/html" href="https://github.com/GmosNM/Nova---Editor/releases/tag/v1.2.0"/>
    <title>Nova 1.2.0</title>
    <content type="html">&lt;h1&gt;Nova 1.2.0&lt;/h1&gt;&lt;p&gt;Stable &amp;amp; ready&lt;/p&gt;</content>
  </entry>
  <entry>
    <link rel="alternate" type="text/html" href="https://github.com/GmosNM/Nova---Editor/releases/tag/v1.3.0-beta.1"/>
    <title>Nova 1.3.0-beta.1</title>
    <content type="html">&lt;p&gt;Beta notes&lt;/p&gt;</content>
  </entry>
  <entry>
    <link rel="alternate" type="text/html" href="https://github.com/GmosNM/Nova---Editor/releases/tag/v9.0.0-bad%20tag"/>
    <title>Ignored</title>
    <content type="html">ignored</content>
  </entry>
</feed>"#;
        let releases = parse_github_releases_feed(xml);
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].tag_name, "v1.2.0");
        assert!(!releases[0].prerelease);
        assert_eq!(
            releases[0].body,
            "<h1>Nova 1.2.0</h1><p>Stable &amp; ready</p>"
        );
        assert_eq!(releases[1].tag_name, "v1.3.0-beta.1");
        assert!(releases[1].prerelease);

        let (stable, stable_version) =
            select_github_release(&releases, UpdateChannel::Stable).unwrap();
        assert_eq!(stable_version, "1.2.0");
        let manifest = github_feed_manifest(stable, &stable_version, UpdateChannel::Stable).unwrap();
        assert_eq!(manifest.version, "1.2.0");
        assert_eq!(
            manifest.url,
            "https://github.com/GmosNM/Nova---Editor/releases/download/v1.2.0/Nova-1.2.0-x64.exe"
        );
        assert_eq!(manifest.notes, releases[0].body);
        assert_eq!(manifest.size, 0);

        let (beta, beta_version) =
            select_github_release(&releases, UpdateChannel::Beta).unwrap();
        assert_eq!(beta_version, "1.3.0-beta.1");
        assert_eq!(
            github_feed_manifest(beta, &beta_version, UpdateChannel::Beta)
                .unwrap()
                .url,
            "https://github.com/GmosNM/Nova---Editor/releases/download/v1.3.0-beta.1/Nova-1.3.0-beta.1-x64.exe"
        );
        assert!(github_feed_download_url("v1.2.0?bad", CHECKSUM_ASSET_NAME).is_err());
        assert_eq!(decode_xml_entities("a &lt; b &#x26; &#39;c&#39;"), "a < b & 'c'");
    }

    #[test]
    fn checksum_file_parsing_matches_asset_names() {
        let text = "\u{feff}aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  Nova-1.2.0-x64.exe\r\nmalformed-line\nbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb *NovaSetup.exe\n# comment\n";
        assert_eq!(
            parse_checksum_file(text, "Nova-1.2.0-x64.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(
            parse_checksum_file(text, "novasetup.exe").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert!(parse_checksum_file(text, "Nova-9.9.9-x64.exe").is_none());
        let asset = GitHubAsset {
            name: "Nova-1.2.0-x64.exe".to_owned(),
            browser_download_url: "https://example.com/Nova.exe".to_owned(),
            size: 10,
            digest: Some(format!("sha256:{}", "a".repeat(64))),
        };
        assert_eq!(
            github_asset_digest(&asset).map(str::to_owned),
            Some("a".repeat(64))
        );
    }

    #[test]
    fn github_manifest_requires_matching_package_asset() {
        let release = GitHubRelease {
            tag_name: "v1.2.0".to_owned(),
            prerelease: false,
            draft: false,
            body: "notes".to_owned(),
            assets: vec![GitHubAsset {
                name: "Nova-1.2.0-x64.exe".to_owned(),
                browser_download_url: "https://github.com/GmosNM/Nova---Editor/releases/download/v1.2.0/Nova-1.2.0-x64.exe".to_owned(),
                size: 123,
                digest: None,
            }],
        };
        let manifest =
            github_release_manifest(&release, "1.2.0", UpdateChannel::Stable).unwrap();
        assert_eq!(manifest.version, "1.2.0");
        assert_eq!(manifest.size, 123);
        assert_eq!(manifest.url, release.assets[0].browser_download_url);
        let mut missing = release.clone();
        missing.assets.clear();
        assert!(github_release_manifest(&missing, "1.2.0", UpdateChannel::Stable).is_err());
    }

    #[test]
    fn tampered_package_is_rejected_before_staging() {
        let dir = temp_dir("tamper");
        let target = dir.join("Nova.exe");
        fs::write(&target, b"old").unwrap();
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        let (private, public, _) = signature::generate_identity().unwrap();
        let bytes = b"payload".to_vec();
        let mut manifest = UpdateManifest {
            version: "2.0.0".to_owned(),
            channel: UpdateChannel::Stable,
            notes: String::new(),
            url: "https://example.com/Nova.exe".to_owned(),
            sha256: signature::encode_hex(&Sha256::digest(&bytes)),
            size: bytes.len() as u64,
            signature: String::new(),
            key_id: String::new(),
            public_key: String::new(),
        };
        sign_with(&mut manifest, &private);
        let tampered = dir.join("tampered.exe");
        fs::write(&tampered, b"payload-tampered").unwrap();
        assert!(stage_package_file(&data, &manifest, &tampered, &target).is_err());
        let _ = public;
        let _ = fs::remove_dir_all(&dir);
    }
    fn test_git(cwd: &Path, args: &[&str]) {
        let output = hidden_command("git")
            .current_dir(cwd)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Nova Test")
            .env("GIT_AUTHOR_EMAIL", "nova-test@example.com")
            .env("GIT_COMMITTER_NAME", "Nova Test")
            .env("GIT_COMMITTER_EMAIL", "nova-test@example.com")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {:?} failed: {}{}",
            args,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn development_channel_parsing_and_commit_log_parsing() {
        assert_eq!(UpdateChannel::parse("development"), Some(UpdateChannel::Development));
        assert_eq!(UpdateChannel::parse("dev"), Some(UpdateChannel::Development));
        assert_eq!(UpdateChannel::parse("beta"), Some(UpdateChannel::Beta));
        assert_eq!(UpdateChannel::Development.label(), "development");
        assert!(UpdateChannel::all().contains(&UpdateChannel::Development));
        assert!(!release_matches_channel("1.0.0", false, UpdateChannel::Development));

        let parsed = parse_development_commits(
            b"0123456789abcdef0123456789abcdef01234567\x1f0123456\x1fFix updater\x1fAda\x1f2026-12-21T00:00:00Z\r\nbad-line\n",
        );
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].short_hash, "0123456");
        assert_eq!(parsed[0].subject, "Fix updater");
        assert_eq!(parsed[0].author, "Ada");
        assert_eq!(
            cargo_package_field("[package]\nname = \"Nova\"\nversion = \"1.2.3\"\n", "version")
                .as_deref(),
            Some("1.2.3")
        );
        assert_eq!(
            cargo_package_field("[workspace]\nmembers = []\n", "name"),
            None
        );
    }

    #[test]
    fn development_updates_check_commits_fast_forward_and_refuse_dirty_trees() {
        let dir = temp_dir("dev-git");
        let origin = dir.join("origin.git");
        let seed = dir.join("seed");
        fs::create_dir_all(&origin).unwrap();
        fs::create_dir_all(&seed).unwrap();
        test_git(&dir, &["init", "--bare", "--initial-branch=main", origin.to_str().unwrap()]);
        test_git(&seed, &["init", "--initial-branch=main"]);
        test_git(&seed, &["config", "user.name", "Nova Test"]);
        test_git(&seed, &["config", "user.email", "nova-test@example.com"]);
        fs::write(seed.join("Cargo.toml"), "[package]\nname = \"Nova\"\nversion = \"1.0.0\"\n").unwrap();
        fs::write(seed.join("tracked.txt"), "one\n").unwrap();
        test_git(&seed, &["add", "."]);
        test_git(&seed, &["commit", "-m", "initial"]);
        test_git(&seed, &["remote", "add", "origin", origin.to_str().unwrap()]);
        test_git(&seed, &["push", "-u", "origin", "main"]);
        let clone = dir.join("clone");
        test_git(&dir, &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()]);
        test_git(&clone, &["config", "user.name", "Nova Test"]);
        test_git(&clone, &["config", "user.email", "nova-test@example.com"]);

        fs::write(seed.join("tracked.txt"), "two\n").unwrap();
        test_git(&seed, &["add", "."]);
        test_git(&seed, &["commit", "-m", "second change"]);
        test_git(&seed, &["push", "origin", "main"]);

        let check =
            check_development_commits_with_options(&clone, &DevelopmentOptions::default())
                .unwrap();
        let commits = check.commits;
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "second change");

        fs::write(clone.join("tracked.txt"), "local edit\n").unwrap();
        assert!(validate_clean_development_repository(&clone).is_err());
        test_git(&clone, &["checkout", "--", "tracked.txt"]);
        validate_clean_development_repository(&clone).unwrap();

        merge_development_upstream(&clone).unwrap();
        assert!(
            check_development_commits_with_options(&clone, &DevelopmentOptions::default())
                .unwrap()
                .commits
                .is_empty()
        );
        assert_eq!(fs::read_to_string(clone.join("tracked.txt")).unwrap().trim(), "two");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn development_branch_and_commit_selection() {
        let dir = temp_dir("dev-targets");
        let origin = dir.join("origin.git");
        let seed = dir.join("seed");
        fs::create_dir_all(&origin).unwrap();
        fs::create_dir_all(&seed).unwrap();
        test_git(
            &dir,
            &["init", "--bare", "--initial-branch=main", origin.to_str().unwrap()],
        );
        test_git(&seed, &["init", "--initial-branch=main"]);
        test_git(&seed, &["config", "user.name", "Nova Test"]);
        test_git(&seed, &["config", "user.email", "nova-test@example.com"]);
        fs::write(
            seed.join("Cargo.toml"),
            "[package]\nname = \"Nova\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        fs::write(seed.join("tracked.txt"), "one\n").unwrap();
        test_git(&seed, &["add", "."]);
        test_git(&seed, &["commit", "-m", "initial"]);
        test_git(
            &seed,
            &["remote", "add", "origin", origin.to_str().unwrap()],
        );
        test_git(&seed, &["push", "-u", "origin", "main"]);
        let clone = dir.join("clone");
        test_git(
            &dir,
            &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        test_git(&clone, &["config", "user.name", "Nova Test"]);
        test_git(&clone, &["config", "user.email", "nova-test@example.com"]);

        test_git(&seed, &["switch", "-c", "feature"]);
        fs::write(seed.join("tracked.txt"), "feature-one\n").unwrap();
        test_git(&seed, &["add", "."]);
        test_git(&seed, &["commit", "-m", "feature work"]);
        test_git(&seed, &["push", "-u", "origin", "feature"]);
        test_git(&seed, &["switch", "main"]);
        fs::write(seed.join("tracked.txt"), "two\n").unwrap();
        test_git(&seed, &["add", "."]);
        test_git(&seed, &["commit", "-m", "second change"]);
        test_git(&seed, &["push", "origin", "main"]);
        let main_hash = String::from_utf8_lossy(&run_git(&seed, &["rev-parse", "main"]).unwrap())
            .trim()
            .to_owned();

        let main_check =
            check_development_commits_with_options(&clone, &DevelopmentOptions::default())
                .unwrap();
        assert_eq!(main_check.current_branch, "main");
        assert!(main_check.branches.iter().any(|branch| branch == "main"));
        assert_eq!(main_check.commits.len(), 1);
        assert_eq!(main_check.commits[0].subject, "second change");

        let feature_options = DevelopmentOptions {
            branch: "feature".to_owned(),
            ..Default::default()
        };
        let feature_check =
            check_development_commits_with_options(&clone, &feature_options).unwrap();
        assert_eq!(feature_check.target, "origin/feature");
        assert_eq!(feature_check.commits.len(), 1);
        assert_eq!(feature_check.commits[0].subject, "feature work");

        let commits = sync_development_target(&clone, &feature_options).unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(current_development_branch(&clone), "feature");
        assert_eq!(
            fs::read_to_string(clone.join("tracked.txt")).unwrap().trim(),
            "feature-one"
        );

        let commit_options = DevelopmentOptions {
            commit: main_hash[..8].to_owned(),
            ..Default::default()
        };
        let commits = sync_development_target(&clone, &commit_options).unwrap();
        assert!(commits.is_empty());
        let (full, _, _) = development_head(&clone).unwrap();
        assert_eq!(full, main_hash);
        assert!(current_development_branch(&clone).is_empty());
        assert_eq!(
            fs::read_to_string(clone.join("tracked.txt")).unwrap().trim(),
            "two"
        );

        let invalid = DevelopmentOptions {
            branch: "-unsafe".to_owned(),
            ..Default::default()
        };
        assert!(check_development_commits_with_options(&clone, &invalid).is_err());
        assert!(sync_development_target(&clone, &invalid).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn development_update_reports_cancellation() {
        let dir = temp_dir("dev-cancel");
        let repo = dir.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let data = dir.join("data");
        let target = dir.join("Nova.exe");
        fs::write(&target, b"binary").unwrap();
        let cancel = Arc::new(AtomicBool::new(true));
        let (sender, receiver) = std::sync::mpsc::channel();
        run_development_update(
            &data,
            &repo,
            &target,
            &DevelopmentOptions::default(),
            cancel,
            sender,
        );
        match receiver.recv_timeout(Duration::from_secs(5)).unwrap() {
            DevelopmentBuildEvent::Cancelled => {}
            other => panic!("expected cancellation event, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn staged_development_rollback_restores_backup_executable() {
        let dir = temp_dir("dev-rollback");
        let install = dir.join("install");
        fs::create_dir_all(&install).unwrap();
        let target = install.join("Nova.exe");
        fs::write(&target, b"current-binary").unwrap();
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        assert!(stage_development_rollback(&data, &target).is_err());
        let backup = backup_path(&data, &target);
        fs::create_dir_all(backup.parent().unwrap()).unwrap();
        fs::write(&backup, b"previous-binary").unwrap();
        let state = stage_development_rollback(&data, &target).unwrap();
        assert_eq!(state.phase, "staged");
        assert_eq!(state.channel, UpdateChannel::Development);
        assert!(parse_version(&state.version).is_some());
        assert_eq!(fs::read(staged_path(&data)).unwrap(), b"previous-binary");
        let plan = plan_startup(read_state(&data).as_ref(), &data, &target, &[]);
        let RecoveryPlan::Apply(command) = plan else {
            panic!("expected rollback staging apply, got {plan:?}");
        };
        apply_files(&data, &command).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"previous-binary");
        assert_eq!(fs::read(&backup).unwrap(), b"current-binary");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn staged_development_build_applies_regardless_of_version_ordering() {
        let dir = temp_dir("dev-stage");
        let install = dir.join("install");
        fs::create_dir_all(&install).unwrap();
        let target = install.join("Nova.exe");
        fs::write(&target, b"old-binary").unwrap();
        let data = dir.join("data");
        fs::create_dir_all(&data).unwrap();
        let built = dir.join("Nova-built.exe");
        fs::write(&built, b"dev-binary").unwrap();
        let state =
            stage_development_build(&data, &built, &target, "0.0.1-dev.123.abc1234").unwrap();
        assert_eq!(state.channel, UpdateChannel::Development);
        assert_eq!(state.phase, "staged");
        install_initialized_state(&data);
        assert_eq!(read_state(&data).unwrap().phase, "staged");
        let plan = plan_startup(read_state(&data).as_ref(), &data, &target, &[]);
        let RecoveryPlan::Apply(command) = plan else {
            panic!("expected development build apply, got {plan:?}");
        };
        assert_eq!(command.channel, UpdateChannel::Development);
        assert!(stage_development_build(&data, &built, &target, "not-a-version").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
