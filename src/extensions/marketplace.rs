use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use crc32fast::Hasher;
use flate2::read::DeflateDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const MARKETPLACE_QUERY_URL: &str =
    "https://marketplace.visualstudio.com/_apis/public/gallery/extensionquery";
const VSIX_ASSET_TYPE: &str = "Microsoft.VisualStudio.Services.VSIXPackage";
const MAX_SEARCH_RESPONSE: usize = 8 * 1024 * 1024;
const MAX_VSIX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_STDERR_BYTES: u64 = 64 * 1024;
const MAX_CENTRAL_DIRECTORY_BYTES: u64 = 16 * 1024 * 1024;
const SEARCH_TIMEOUT_SECS: u64 = 20;
const DOWNLOAD_TIMEOUT_SECS: u64 = 120;
const CONNECT_TIMEOUT_SECS: u64 = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteSearchResult {
    pub total: u64,
    pub entries: Vec<RemoteExtension>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteExtension {
    pub id: String,
    pub publisher: String,
    pub publisher_display: String,
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub version: String,
    pub installs: u64,
    pub rating: f32,
    pub rating_count: u64,
    pub verified: bool,
    pub categories: Vec<String>,
    pub download_url: String,
    pub sha256: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct ZipLimits {
    pub max_entries: usize,
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
    pub max_path_bytes: usize,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_entries: 8192,
            max_files: 4096,
            max_file_bytes: 64 * 1024 * 1024,
            max_total_bytes: 128 * 1024 * 1024,
            max_path_bytes: 240,
        }
    }
}

#[derive(Deserialize, Default)]
struct QueryResponse {
    #[serde(default)]
    results: Vec<QueryResult>,
}

#[derive(Deserialize, Default)]
struct QueryResult {
    #[serde(default)]
    extensions: Vec<RawExtension>,
    #[serde(default, rename = "resultMetadata")]
    result_metadata: Vec<RawMetadata>,
}

#[derive(Deserialize, Default)]
struct RawExtension {
    #[serde(default)]
    publisher: RawPublisher,
    #[serde(default, rename = "extensionName")]
    extension_name: String,
    #[serde(default, rename = "displayName")]
    display_name: String,
    #[serde(default, rename = "shortDescription")]
    short_description: String,
    #[serde(default)]
    versions: Vec<RawVersion>,
    #[serde(default)]
    statistics: Vec<RawStatistic>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize, Default)]
struct RawPublisher {
    #[serde(default, rename = "publisherName")]
    publisher_name: String,
    #[serde(default, rename = "displayName")]
    display_name: String,
    #[serde(default)]
    flags: String,
    #[serde(default, rename = "isDomainVerified")]
    is_domain_verified: bool,
}

#[derive(Deserialize, Default)]
struct RawVersion {
    #[serde(default)]
    version: String,
    #[serde(default)]
    files: Vec<RawFile>,
    #[serde(default)]
    properties: Vec<RawProperty>,
}

#[derive(Deserialize, Default)]
struct RawFile {
    #[serde(default, rename = "assetType")]
    asset_type: String,
    #[serde(default)]
    source: String,
}

#[derive(Deserialize, Default)]
struct RawProperty {
    #[serde(default)]
    key: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize, Default)]
struct RawStatistic {
    #[serde(default, rename = "statisticName")]
    statistic_name: String,
    #[serde(default)]
    value: f64,
}

#[derive(Deserialize, Default)]
struct RawMetadata {
    #[serde(default, rename = "metadataType")]
    metadata_type: String,
    #[serde(default, rename = "metadataItems")]
    metadata_items: Vec<RawMetadataItem>,
}

#[derive(Deserialize, Default)]
struct RawMetadataItem {
    #[serde(default)]
    count: u64,
}

pub fn search(query: &str, page: u32, page_size: u32) -> Result<RemoteSearchResult, String> {
    let page = page.max(1);
    let page_size = page_size.clamp(1, 50);
    let body = search_request_json(query, page, page_size);
    let args = vec![
        "-sS".to_string(),
        "-f".to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--connect-timeout".to_string(),
        CONNECT_TIMEOUT_SECS.to_string(),
        "--max-time".to_string(),
        SEARCH_TIMEOUT_SECS.to_string(),
        "-X".to_string(),
        "POST".to_string(),
        "-H".to_string(),
        "Accept: application/json;api-version=7.2-preview.1".to_string(),
        "-H".to_string(),
        "Content-Type: application/json".to_string(),
        "-H".to_string(),
        "User-Agent: Nova/0.1".to_string(),
        "--data-binary".to_string(),
        "@-".to_string(),
        MARKETPLACE_QUERY_URL.to_string(),
    ];
    let bytes = run_curl(&args, Some(body.as_bytes()), MAX_SEARCH_RESPONSE)?;
    parse_search_response(&bytes)
}

fn search_request_json(query: &str, page: u32, page_size: u32) -> String {
    let query = query.trim();
    let mut criteria = Vec::new();
    if !query.is_empty() {
        criteria.push(serde_json::json!({ "filterType": 10, "value": query }));
    }
    criteria.push(serde_json::json!({ "filterType": 8, "value": "Microsoft.VisualStudio.Code" }));
    let sort_by = if query.is_empty() { 4 } else { 0 };
    serde_json::json!({
        "filters": [{
            "criteria": criteria,
            "pageNumber": page,
            "pageSize": page_size,
            "sortBy": sort_by,
            "sortOrder": 0
        }],
        "assetTypes": [VSIX_ASSET_TYPE],
        "flags": 914
    })
    .to_string()
}

fn parse_search_response(bytes: &[u8]) -> Result<RemoteSearchResult, String> {
    let response: QueryResponse = serde_json::from_slice(bytes)
        .map_err(|error| format!("VS Marketplace returned an invalid response: {error}"))?;
    let Some(result) = response.results.first() else {
        return Ok(RemoteSearchResult::default());
    };
    let mut entries = Vec::new();
    for raw in &result.extensions {
        let publisher = raw.publisher.publisher_name.trim().to_ascii_lowercase();
        let name = raw.extension_name.trim().to_ascii_lowercase();
        if publisher.is_empty() || name.is_empty() {
            continue;
        }
        let id = format!("{publisher}.{name}");
        if !safe_remote_id(&id) {
            continue;
        }
        let Some((version, download_url, sha256)) = pick_version(&raw.versions) else {
            continue;
        };
        let installs = raw
            .statistics
            .iter()
            .find(|stat| stat.statistic_name.eq_ignore_ascii_case("install"))
            .map(|stat| stat.value.max(0.0) as u64)
            .unwrap_or(0);
        let rating = raw
            .statistics
            .iter()
            .find(|stat| stat.statistic_name.eq_ignore_ascii_case("averagerating"))
            .map(|stat| stat.value.clamp(0.0, 5.0) as f32)
            .unwrap_or(0.0);
        let rating_count = raw
            .statistics
            .iter()
            .find(|stat| stat.statistic_name.eq_ignore_ascii_case("ratingcount"))
            .map(|stat| stat.value.max(0.0) as u64)
            .unwrap_or(0);
        let display_name = if raw.display_name.trim().is_empty() {
            raw.extension_name.trim().to_string()
        } else {
            raw.display_name.trim().to_string()
        };
        let publisher_display = if raw.publisher.display_name.trim().is_empty() {
            raw.publisher.publisher_name.trim().to_string()
        } else {
            raw.publisher.display_name.trim().to_string()
        };
        let verified = raw.publisher.is_domain_verified
            || raw
                .publisher
                .flags
                .split(',')
                .any(|flag| flag.trim().eq_ignore_ascii_case("verified"));
        let categories = parse_categories(&raw, &version);
        entries.push(RemoteExtension {
            id,
            publisher: raw.publisher.publisher_name.trim().to_string(),
            publisher_display,
            name: raw.extension_name.trim().to_string(),
            display_name,
            description: raw.short_description.trim().to_string(),
            version,
            installs,
            rating,
            rating_count,
            verified,
            categories,
            download_url,
            sha256,
        });
    }
    let total = result
        .result_metadata
        .iter()
        .find(|metadata| metadata.metadata_type.eq_ignore_ascii_case("ResultCount"))
        .and_then(|metadata| metadata.metadata_items.first())
        .map(|item| item.count)
        .filter(|count| *count > 0)
        .unwrap_or(entries.len() as u64);
    Ok(RemoteSearchResult { total, entries })
}

fn parse_categories(raw: &RawExtension, version_label: &str) -> Vec<String> {
    let mut categories = Vec::new();
    let mut push = |value: &str| {
        let trimmed = value.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 64
            && !trimmed.starts_with("__")
            && !categories
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            categories.push(trimmed.to_owned());
        }
    };
    for tag in &raw.tags {
        push(tag);
    }
    if let Some(version) = raw
        .versions
        .iter()
        .find(|version| version.version.trim() == version_label)
    {
        for property in &version.properties {
            if !property.key.to_ascii_lowercase().contains("categories") {
                continue;
            }
            let value = property.value.trim();
            if let Ok(serde_json::Value::Array(items)) =
                serde_json::from_str::<serde_json::Value>(value)
            {
                for item in items {
                    if let Some(item) = item.as_str() {
                        push(item);
                    }
                }
            } else {
                for item in value.split(',') {
                    push(item);
                }
            }
        }
    }
    categories.truncate(8);
    categories
}

fn pick_version(versions: &[RawVersion]) -> Option<(String, String, Option<String>)> {
    let mut fallback = None;
    for version in versions {
        let value = version.version.trim();
        if !safe_version_label(value) {
            continue;
        }
        let Some(file) = version.files.iter().find(|file| {
            file.asset_type == VSIX_ASSET_TYPE && is_allowed_download_url(file.source.trim())
        }) else {
            continue;
        };
        let sha256 = version
            .properties
            .iter()
            .find(|property| {
                property
                    .key
                    .eq_ignore_ascii_case("Microsoft.VisualStudio.Services.VsixSha256")
            })
            .map(|property| property.value.trim().to_ascii_lowercase())
            .filter(|value| value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit()));
        let prerelease = version.properties.iter().any(|property| {
            property
                .key
                .eq_ignore_ascii_case("Microsoft.VisualStudio.Code.PreRelease")
                && property.value.trim().eq_ignore_ascii_case("true")
        });
        let candidate = (
            value.to_string(),
            file.source.trim().to_string(),
            sha256,
        );
        if prerelease {
            if fallback.is_none() {
                fallback = Some(candidate);
            }
        } else {
            return Some(candidate);
        }
    }
    fallback
}

fn safe_remote_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 120
        && !id.contains("..")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn safe_version_label(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn is_allowed_download_url(url: &str) -> bool {
    if url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    if host
        .chars()
        .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
        || host.contains("..")
    {
        return false;
    }
    if host == "marketplace.visualstudio.com" {
        return true;
    }
    for suffix in [".gallerycdn.vsassets.io", ".gallery.vsassets.io"] {
        if let Some(prefix) = host.strip_suffix(suffix) {
            return !prefix.is_empty() && !prefix.starts_with('.') && !prefix.ends_with('.');
        }
    }
    false
}

fn command_with_window_hidden(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn run_curl(args: &[String], body: Option<&[u8]>, max_output: usize) -> Result<Vec<u8>, String> {
    let mut command = command_with_window_hidden("curl");
    command
        .args(args)
        .stdin(if body.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start curl for VS Marketplace: {error}"))?;
    if let Some(body) = body {
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("VS Marketplace request stdin was unavailable".to_string());
        };
        if let Err(error) = stdin.write_all(body) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("could not send VS Marketplace request: {error}"));
        }
    }
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("VS Marketplace response stdout was unavailable".to_string());
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("VS Marketplace response stderr was unavailable".to_string());
    };
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut limited = stderr.take(MAX_STDERR_BYTES);
        let _ = limited.read_to_end(&mut bytes);
        bytes
    });
    let mut output = Vec::new();
    let mut limited = stdout.take((max_output + 1) as u64);
    let read_result = limited.read_to_end(&mut output);
    if let Err(error) = read_result {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_reader.join();
        return Err(format!("could not read VS Marketplace response: {error}"));
    }
    if output.len() > max_output {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_reader.join();
        return Err("VS Marketplace response exceeded the size limit".to_string());
    }
    let status = child
        .wait()
        .map_err(|error| format!("waiting for VS Marketplace request failed: {error}"))?;
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if detail.is_empty() {
            format!("VS Marketplace request failed with {status}")
        } else {
            format!("VS Marketplace request failed: {detail}")
        });
    }
    Ok(output)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut output, "{byte:02x}");
    }
    output
}

#[cfg(test)]
fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(Sha256::digest(bytes).as_slice())
}

pub fn download_and_extract(
    extension: &RemoteExtension,
    registry_root: &Path,
) -> Result<PathBuf, String> {
    if !safe_remote_id(&extension.id) {
        return Err(format!(
            "VS Marketplace package id `{}` is not a safe extension id",
            extension.id
        ));
    }
    if !safe_version_label(&extension.version) {
        return Err(format!(
            "{}: version `{}` is not a safe version label",
            extension.id, extension.version
        ));
    }
    if !is_allowed_download_url(&extension.download_url) {
        return Err(format!(
            "{}: download URL is not an allowed VS Marketplace HTTPS host",
            extension.id
        ));
    }
    let downloads = registry_root.join("downloads");
    fs::create_dir_all(&downloads)
        .map_err(|error| format!("could not create extension download directory: {error}"))?;
    let suffix = format!("{}-{}", extension.id, extension.version);
    let staging = downloads.join(format!("{suffix}-{}", std::process::id()));
    let archive = downloads.join(format!(".nova-{suffix}-{}.vsix", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(&archive);
    fs::create_dir_all(&staging)
        .map_err(|error| format!("could not create extension staging directory: {error}"))?;
    let result = (|| -> Result<(), String> {
        download_vsix(
            &extension.download_url,
            &archive,
            extension.sha256.as_deref(),
            MAX_VSIX_BYTES,
        )?;
        let mut file = File::open(&archive)
            .map_err(|error| format!("could not open downloaded VSIX: {error}"))?;
        extract_vsix(&mut file, &staging, &ZipLimits::default())
            .map_err(|error| format!("{}: invalid VSIX package: {error}", extension.id))?;
        if !staging.join("extension.json").is_file() && !staging.join("package.json").is_file() {
            return Err(format!(
                "{}: downloaded VSIX did not contain extension.json or package.json at the package root",
                extension.id
            ));
        }
        Ok(())
    })();
    let _ = fs::remove_file(&archive);
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(staging)
}

fn download_vsix(
    url: &str,
    destination: &Path,
    expected_sha256: Option<&str>,
    max_bytes: u64,
) -> Result<(), String> {
    if !is_allowed_download_url(url) {
        return Err("download URL is not an allowed VS Marketplace HTTPS host".to_string());
    }
    let mut output = File::create(destination)
        .map_err(|error| format!("could not create VSIX download file: {error}"))?;
    let args = vec![
        "-sS".to_string(),
        "-f".to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--connect-timeout".to_string(),
        CONNECT_TIMEOUT_SECS.to_string(),
        "--max-time".to_string(),
        DOWNLOAD_TIMEOUT_SECS.to_string(),
        url.to_string(),
    ];
    let mut command = command_with_window_hidden("curl");
    command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = fs::remove_file(destination);
            return Err(format!("could not start curl for VSIX download: {error}"));
        }
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_file(destination);
        return Err("VSIX download stdout was unavailable".to_string());
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_file(destination);
        return Err("VSIX download stderr was unavailable".to_string());
    };
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut limited = stderr.take(MAX_STDERR_BYTES);
        let _ = limited.read_to_end(&mut bytes);
        bytes
    });
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 32 * 1024];
    let mut failure = None;
    loop {
        match stdout.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                total += count as u64;
                if total > max_bytes {
                    failure = Some("VSIX download exceeded the 128 MiB limit".to_string());
                    break;
                }
                hasher.update(&buffer[..count]);
                if let Err(error) = output.write_all(&buffer[..count]) {
                    failure = Some(format!("could not write VSIX download: {error}"));
                    break;
                }
            }
            Err(error) => {
                failure = Some(format!("could not read VSIX download: {error}"));
                break;
            }
        }
    }
    drop(output);
    if let Some(error) = failure {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_reader.join();
        let _ = fs::remove_file(destination);
        return Err(error);
    }
    let status = child.wait();
    let stderr = stderr_reader.join().unwrap_or_default();
    let status = match status {
        Ok(status) => status,
        Err(error) => {
            let _ = fs::remove_file(destination);
            return Err(format!("waiting for VSIX download failed: {error}"));
        }
    };
    if !status.success() {
        let _ = fs::remove_file(destination);
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if detail.is_empty() {
            format!("VSIX download failed with {status}")
        } else {
            format!("VSIX download failed: {detail}")
        });
    }
    if total == 0 {
        let _ = fs::remove_file(destination);
        return Err("VSIX download was empty".to_string());
    }
    if let Some(expected) = expected_sha256 {
        let actual = hasher.finalize();
        let actual_hex = hex_encode(actual.as_slice());
        if !actual_hex.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(destination);
            return Err(format!(
                "VSIX checksum mismatch (expected {expected}, got {actual_hex})"
            ));
        }
    }
    Ok(())
}

struct CentralEntry {
    raw_name: Vec<u8>,
    name: String,
    method: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
    external_attrs: u32,
}

fn le_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let slice = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn le_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn validate_archive_name(name: &str, max_bytes: usize) -> Result<(), String> {
    if name.is_empty()
        || name.len() > max_bytes + 64
        || name.contains('\0')
        || name.contains('\\')
        || name.contains(':')
        || name.starts_with('/')
        || name.chars().any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
    {
        return Err(format!("unsafe archive entry path `{name}`"));
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    if trimmed.is_empty() {
        return Err(format!("unsafe archive entry path `{name}`"));
    }
    let components: Vec<&str> = trimmed.split('/').collect();
    if components.len() > 32 {
        return Err(format!("archive entry path is too deep: `{name}`"));
    }
    for component in components {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with('.')
            || component.ends_with(' ')
            || is_windows_reserved_name(component)
        {
            return Err(format!("unsafe archive entry path `{name}`"));
        }
    }
    Ok(())
}

fn is_windows_reserved_name(component: &str) -> bool {
    let base = component
        .split('.')
        .next()
        .unwrap_or(component)
        .trim()
        .to_ascii_uppercase();
    matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit()
            && base.as_bytes()[3] != b'0')
}

fn relative_extract_path(
    name: &str,
    strip_extension_dir: bool,
    max_path_bytes: usize,
) -> Result<Option<PathBuf>, String> {
    if name.ends_with('/') {
        return Ok(None);
    }
    let relative = if strip_extension_dir {
        let Some(rest) = name.strip_prefix("extension/") else {
            return Ok(None);
        };
        if rest.is_empty() || rest.ends_with('/') {
            return Ok(None);
        }
        rest
    } else {
        if matches!(name, "extension.vsixmanifest" | "[Content_Types].xml")
            || name.starts_with("_rels/")
        {
            return Ok(None);
        }
        name
    };
    if relative.len() > max_path_bytes {
        return Err(format!("archive entry path is too long: `{name}`"));
    }
    let mut path = PathBuf::new();
    for component in relative.split('/') {
        if component == "node_modules" || component == ".git" || component == "target" {
            return Ok(None);
        }
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.ends_with('.')
            || component.ends_with(' ')
            || is_windows_reserved_name(component)
        {
            return Err(format!("unsafe archive entry path `{name}`"));
        }
        path.push(component);
    }
    if path.as_os_str().is_empty() {
        Ok(None)
    } else {
        Ok(Some(path))
    }
}

fn skip_ignored_path(path: &Path) -> bool {
    path.components().any(|component| match component {
        std::path::Component::Normal(name) => {
            let name = name.to_string_lossy();
            matches!(name.as_ref(), "node_modules" | ".git" | "target")
        }
        _ => false,
    })
}

pub fn extract_vsix<R: Read + Seek>(
    reader: &mut R,
    destination: &Path,
    limits: &ZipLimits,
) -> Result<(), String> {
    let file_len = reader
        .seek(SeekFrom::End(0))
        .map_err(|error| format!("could not measure VSIX: {error}"))?;
    if file_len < 22 {
        return Err("file is not a ZIP archive".to_string());
    }
    let tail_len = file_len.min(22 + 65535 + 20) as usize;
    let tail_start = file_len - tail_len as u64;
    reader
        .seek(SeekFrom::Start(tail_start))
        .map_err(|error| format!("could not seek VSIX: {error}"))?;
    let mut tail = vec![0u8; tail_len];
    reader
        .read_exact(&mut tail)
        .map_err(|error| format!("could not read VSIX: {error}"))?;
    let mut eocd_offset = None;
    for index in (0..=tail.len() - 22).rev() {
        if le_u32(&tail, index) == Some(0x0605_4b50) {
            let comment_len = le_u16(&tail, index + 20).unwrap_or(0) as usize;
            if index + 22 + comment_len == tail.len() {
                eocd_offset = Some(index);
                break;
            }
        }
    }
    let eocd = eocd_offset.ok_or_else(|| "file is not a ZIP archive".to_string())?;
    let disk_number = le_u16(&tail, eocd + 4).unwrap_or(0);
    let cd_disk = le_u16(&tail, eocd + 6).unwrap_or(0);
    let entries_disk = le_u16(&tail, eocd + 8).unwrap_or(0);
    let entries_total = le_u16(&tail, eocd + 10).unwrap_or(0) as usize;
    let cd_size = le_u32(&tail, eocd + 12).unwrap_or(0) as u64;
    let cd_offset = le_u32(&tail, eocd + 16).unwrap_or(0) as u64;
    if disk_number != 0 || cd_disk != 0 || entries_disk as usize != entries_total {
        return Err("multi-disk ZIP archives are not supported".to_string());
    }
    if entries_total == 0xFFFF
        || cd_size == u32::MAX as u64
        || cd_offset == u32::MAX as u64
    {
        return Err("ZIP64 archives are not supported".to_string());
    }
    if entries_total > limits.max_entries {
        return Err(format!(
            "archive contains too many entries ({entries_total}, limit {})",
            limits.max_entries
        ));
    }
    if cd_size > MAX_CENTRAL_DIRECTORY_BYTES || cd_size > file_len {
        return Err("archive central directory is too large".to_string());
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "archive central directory offset overflow".to_string())?;
    if cd_end > file_len {
        return Err("archive central directory is out of bounds".to_string());
    }
    reader
        .seek(SeekFrom::Start(cd_offset))
        .map_err(|error| format!("could not seek VSIX central directory: {error}"))?;
    let mut central = vec![0u8; cd_size as usize];
    reader
        .read_exact(&mut central)
        .map_err(|error| format!("could not read VSIX central directory: {error}"))?;
    let mut entries = Vec::with_capacity(entries_total);
    let mut cursor = 0usize;
    for _ in 0..entries_total {
        if cursor + 46 > central.len() || le_u32(&central, cursor) != Some(0x0201_4b50) {
            return Err("invalid ZIP central directory".to_string());
        }
        let flags = le_u16(&central, cursor + 8).unwrap_or(0);
        let method = le_u16(&central, cursor + 10).unwrap_or(0);
        let crc32 = le_u32(&central, cursor + 16).unwrap_or(0);
        let comp_size = le_u32(&central, cursor + 20).unwrap_or(0) as u64;
        let uncomp_size = le_u32(&central, cursor + 24).unwrap_or(0) as u64;
        let name_len = le_u16(&central, cursor + 28).unwrap_or(0) as usize;
        let extra_len = le_u16(&central, cursor + 30).unwrap_or(0) as usize;
        let comment_len = le_u16(&central, cursor + 32).unwrap_or(0) as usize;
        let external_attrs = le_u32(&central, cursor + 38).unwrap_or(0);
        let local_offset = le_u32(&central, cursor + 42).unwrap_or(0) as u64;
        let name_start = cursor + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| "ZIP entry name overflow".to_string())?;
        let entry_end = name_end
            .checked_add(extra_len)
            .and_then(|value| value.checked_add(comment_len))
            .ok_or_else(|| "ZIP entry metadata overflow".to_string())?;
        if entry_end > central.len() {
            return Err("truncated ZIP central directory entry".to_string());
        }
        if flags & 1 != 0 {
            return Err("encrypted ZIP entries are not supported".to_string());
        }
        if comp_size == u32::MAX as u64
            || uncomp_size == u32::MAX as u64
            || local_offset == u32::MAX as u64
        {
            return Err("ZIP64 entries are not supported".to_string());
        }
        let raw_name = central[name_start..name_end].to_vec();
        let name = String::from_utf8(raw_name.clone())
            .map_err(|_| "archive entry names must be UTF-8".to_string())?;
        validate_archive_name(&name, limits.max_path_bytes)?;
        if !name.ends_with('/') && method != 0 && method != 8 {
            return Err(format!(
                "unsupported ZIP compression method {method} for `{name}`"
            ));
        }
        entries.push(CentralEntry {
            raw_name,
            name,
            method,
            crc32,
            comp_size,
            uncomp_size,
            local_offset,
            external_attrs,
        });
        cursor = entry_end;
    }
    if cursor != central.len() {
        return Err("unexpected trailing data in ZIP central directory".to_string());
    }
    let strip_extension_dir = entries
        .iter()
        .any(|entry| matches!(entry.name.as_str(), "extension/package.json" | "extension/extension.json"));
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    for entry in &entries {
        let file_type = (entry.external_attrs >> 16) & 0o170000;
        if file_type == 0o120000 {
            return Err(format!("symbolic link entries are not allowed: `{}`", entry.name));
        }
        let Some(relative) = relative_extract_path(
            &entry.name,
            strip_extension_dir,
            limits.max_path_bytes,
        )? else {
            continue;
        };
        if file_type != 0 && file_type != 0o100000 {
            return Err(format!("unsupported archive entry type: `{}`", entry.name));
        }
        if skip_ignored_path(&relative) {
            continue;
        }
        if file_count >= limits.max_files {
            return Err(format!(
                "archive contains more than {} files",
                limits.max_files
            ));
        }
        if entry.uncomp_size > limits.max_file_bytes {
            return Err(format!(
                "archive entry `{}` exceeds the per-file size limit",
                entry.name
            ));
        }
        total_bytes = total_bytes
            .checked_add(entry.uncomp_size)
            .ok_or_else(|| "archive size overflow".to_string())?;
        if total_bytes > limits.max_total_bytes {
            return Err("archive exceeds the total extracted size limit".to_string());
        }
        let local_header_end = entry
            .local_offset
            .checked_add(30)
            .ok_or_else(|| "ZIP local header offset overflow".to_string())?;
        if local_header_end > file_len {
            return Err(format!("ZIP entry `{}` has an invalid local header", entry.name));
        }
        reader
            .seek(SeekFrom::Start(entry.local_offset))
            .map_err(|error| format!("could not seek ZIP entry: {error}"))?;
        let mut local = [0u8; 30];
        reader
            .read_exact(&mut local)
            .map_err(|error| format!("could not read ZIP entry header: {error}"))?;
        if le_u32(&local, 0) != Some(0x0403_4b50) {
            return Err(format!("ZIP entry `{}` has an invalid local header", entry.name));
        }
        let local_flags = le_u16(&local, 6).unwrap_or(0);
        let local_method = le_u16(&local, 8).unwrap_or(0);
        let local_name_len = le_u16(&local, 26).unwrap_or(0) as usize;
        let local_extra_len = le_u16(&local, 28).unwrap_or(0) as usize;
        if local_flags & 1 != 0 || local_method != entry.method || local_name_len != entry.raw_name.len() {
            return Err(format!("ZIP entry `{}` does not match its central directory", entry.name));
        }
        let mut local_name = vec![0u8; local_name_len];
        reader
            .read_exact(&mut local_name)
            .map_err(|error| format!("could not read ZIP entry name: {error}"))?;
        if local_name != entry.raw_name {
            return Err(format!("ZIP entry `{}` has a mismatched name", entry.name));
        }
        let data_offset = local_header_end
            .checked_add(local_name_len as u64)
            .and_then(|value| value.checked_add(local_extra_len as u64))
            .ok_or_else(|| "ZIP entry data offset overflow".to_string())?;
        if data_offset > file_len || entry.comp_size > file_len - data_offset {
            return Err(format!("ZIP entry `{}` data is out of bounds", entry.name));
        }
        if entry.method == 0 && entry.comp_size != entry.uncomp_size {
            return Err(format!("stored ZIP entry `{}` has inconsistent sizes", entry.name));
        }
        let destination_path = destination.join(&relative);
        if let Some(parent) = destination_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create extraction directory: {error}"))?;
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination_path)
            .map_err(|error| format!("could not create extracted file `{}`: {error}", entry.name))?;
        let limited = reader.by_ref().take(entry.comp_size);
        let write_result = if entry.method == 0 {
            write_entry_data(limited, &mut output, entry, limits)
        } else {
            write_entry_data(DeflateDecoder::new(limited), &mut output, entry, limits)
        };
        write_result?;
        output
            .flush()
            .map_err(|error| format!("could not flush extracted file `{}`: {error}", entry.name))?;
        file_count += 1;
    }
    if file_count == 0 {
        return Err("archive did not contain any extractable files".to_string());
    }
    Ok(())
}

fn write_entry_data<R: Read>(
    mut source: R,
    output: &mut File,
    entry: &CentralEntry,
    limits: &ZipLimits,
) -> Result<(), String> {
    let mut hasher = Hasher::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 16 * 1024];
    loop {
        let count = source
            .read(&mut buffer)
            .map_err(|error| format!("could not decompress ZIP entry `{}`: {error}", entry.name))?;
        if count == 0 {
            break;
        }
        total += count as u64;
        if total > limits.max_file_bytes {
            return Err(format!(
                "archive entry `{}` exceeds the per-file size limit",
                entry.name
            ));
        }
        if total > entry.uncomp_size {
            return Err(format!(
                "archive entry `{}` is larger than its declared size",
                entry.name
            ));
        }
        hasher.update(&buffer[..count]);
        output
            .write_all(&buffer[..count])
            .map_err(|error| format!("could not write extracted file `{}`: {error}", entry.name))?;
    }
    if total != entry.uncomp_size {
        return Err(format!("archive entry `{}` is truncated", entry.name));
    }
    if hasher.finalize() != entry.crc32 {
        return Err(format!("archive entry `{}` failed CRC verification", entry.name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Cursor;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nova-marketplace-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn search_request_includes_query_and_target() {
        let value: serde_json::Value =
            serde_json::from_str(&search_request_json("  prettier ", 2, 24)).unwrap();
        let filter = &value["filters"][0];
        assert_eq!(filter["pageNumber"], 2);
        assert_eq!(filter["pageSize"], 24);
        assert_eq!(filter["sortBy"], 0);
        let criteria = filter["criteria"].as_array().unwrap();
        assert!(criteria.iter().any(|item| item["filterType"] == 10 && item["value"] == "prettier"));
        assert!(criteria.iter().any(|item| item["filterType"] == 8 && item["value"] == "Microsoft.VisualStudio.Code"));
        assert_eq!(value["assetTypes"][0], VSIX_ASSET_TYPE);

        let popular: serde_json::Value =
            serde_json::from_str(&search_request_json("", 1, 24)).unwrap();
        assert_eq!(popular["filters"][0]["sortBy"], 4);
        assert!(!popular["filters"][0]["criteria"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["filterType"] == 10));
    }

    #[test]
    fn parse_search_response_selects_stable_vsix_and_metadata() {
        let sha = "ab".repeat(32);
        let fixture = serde_json::json!({
            "results": [{
                "extensions": [
                    {
                        "publisher": {
                            "publisherName": "EsbenP",
                            "displayName": "Prettier",
                            "flags": "verified",
                            "isDomainVerified": false
                        },
                        "extensionName": "prettier-vscode",
                        "displayName": "Prettier - Code formatter",
                        "shortDescription": "Code formatter using prettier",
                        "statistics": [
                            { "statisticName": "install", "value": 123456.0 },
                            { "statisticName": "averagerating", "value": 4.5 },
                            { "statisticName": "ratingcount", "value": 987.0 }
                        ],
                        "versions": [
                            {
                                "version": "13.0.0",
                                "properties": [
                                    { "key": "Microsoft.VisualStudio.Code.PreRelease", "value": "true" }
                                ],
                                "files": [
                                    {
                                        "assetType": VSIX_ASSET_TYPE,
                                        "source": "https://esbenp.gallerycdn.vsassets.io/extensions/esbenp/prettier-vscode/13.0.0/1/Microsoft.VisualStudio.Services.VSIXPackage"
                                    }
                                ]
                            },
                            {
                                "version": "12.4.0",
                                "properties": [
                                    { "key": "Microsoft.VisualStudio.Services.VsixSha256", "value": sha },
                                    { "key": "Microsoft.VisualStudio.Code.Categories", "value": "[\"Programming Languages\",\"Formatters\"]" }
                                ],
                                "files": [
                                    {
                                        "assetType": VSIX_ASSET_TYPE,
                                        "source": "https://esbenp.gallerycdn.vsassets.io/extensions/esbenp/prettier-vscode/12.4.0/2/Microsoft.VisualStudio.Services.VSIXPackage"
                                    }
                                ]
                            }
                        ]
                    },
                    {
                        "publisher": { "publisherName": "evil", "flags": "" },
                        "extensionName": "bad-url",
                        "versions": [
                            {
                                "version": "1.0.0",
                                "files": [
                                    { "assetType": VSIX_ASSET_TYPE, "source": "https://evil.example.com/pkg.vsix" }
                                ]
                            }
                        ]
                    }
                ],
                "resultMetadata": [
                    {
                        "metadataType": "ResultCount",
                        "metadataItems": [{ "name": "TotalCount", "count": 42 }]
                    }
                ]
            }]
        });
        let parsed = parse_search_response(fixture.to_string().as_bytes()).unwrap();
        assert_eq!(parsed.total, 42);
        assert_eq!(parsed.entries.len(), 1);
        let entry = &parsed.entries[0];
        assert_eq!(entry.id, "esbenp.prettier-vscode");
        assert_eq!(entry.publisher_display, "Prettier");
        assert_eq!(entry.display_name, "Prettier - Code formatter");
        assert_eq!(entry.version, "12.4.0");
        assert_eq!(
            entry.categories,
            vec!["Programming Languages".to_string(), "Formatters".to_string()]
        );
        assert_eq!(entry.installs, 123456);
        assert!((entry.rating - 4.5).abs() < 0.001);
        assert_eq!(entry.rating_count, 987);
        assert!(entry.verified);
        assert_eq!(entry.sha256.as_deref(), Some(sha.as_str()));
        assert_eq!(
            entry.download_url,
            "https://esbenp.gallerycdn.vsassets.io/extensions/esbenp/prettier-vscode/12.4.0/2/Microsoft.VisualStudio.Services.VSIXPackage"
        );
    }

    #[test]
    fn download_url_allowlist_rejects_untrusted_hosts_and_http() {
        assert!(is_allowed_download_url(
            "https://esbenp.gallerycdn.vsassets.io/extensions/esbenp/prettier-vscode/12.4.0/1/Microsoft.VisualStudio.Services.VSIXPackage"
        ));
        assert!(is_allowed_download_url(
            "https://esbenp.gallery.vsassets.io/_apis/public/gallery/publisher/esbenp/extension/prettier-vscode/12.4.0/assetbyname/Microsoft.VisualStudio.Services.VSIXPackage"
        ));
        assert!(is_allowed_download_url(
            "https://marketplace.visualstudio.com/_apis/public/gallery/publishers/x/vsextensions/y/1.0.0/vspackage"
        ));
        assert!(!is_allowed_download_url("http://esbenp.gallerycdn.vsassets.io/x"));
        assert!(!is_allowed_download_url("https://evil.example.com/x"));
        assert!(!is_allowed_download_url("https://gallerycdn.vsassets.io.evil.com/x"));
        assert!(!is_allowed_download_url("https://user@esbenp.gallerycdn.vsassets.io/x"));
        assert!(!is_allowed_download_url("https://esbenp.gallerycdn.vsassets.io:443/x"));
        assert!(!is_allowed_download_url("ftp://marketplace.visualstudio.com/x"));
        assert!(!is_allowed_download_url("https://.gallerycdn.vsassets.io/x"));
    }

    #[test]
    fn sha256_hex_matches_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn extract_vsix_strips_extension_prefix_and_skips_node_modules() {
        let directory = TempDir::new("extract-ok");
        let zip = build_zip(&[
            ("[Content_Types].xml", b"<Types/>", false, 0),
            ("extension/package.json", br#"{"name":"demo"}"#, false, 0),
            ("extension/themes/dark.json", b"{\"colors\":{}}", true, 0),
            ("extension/node_modules/pkg/index.js", b"module.exports = 1;", false, 0),
        ]);
        let mut cursor = Cursor::new(zip);
        extract_vsix(&mut cursor, directory.path(), &ZipLimits::default()).unwrap();
        assert_eq!(
            fs::read_to_string(directory.path().join("package.json")).unwrap(),
            r#"{"name":"demo"}"#
        );
        assert_eq!(
            fs::read_to_string(directory.path().join("themes/dark.json")).unwrap(),
            "{\"colors\":{}}"
        );
        assert!(!directory.path().join("node_modules").exists());
        assert!(!directory.path().join("[Content_Types].xml").exists());
        assert!(!directory.path().join("extension").exists());
    }

    #[test]
    fn extract_vsix_rejects_traversal_and_symlinks() {
        let directory = TempDir::new("extract-unsafe");
        let traversal = build_zip(&[
            ("extension/package.json", b"{}", false, 0),
            ("extension/../evil.txt", b"evil", false, 0),
        ]);
        let mut cursor = Cursor::new(traversal);
        let error = extract_vsix(&mut cursor, directory.path(), &ZipLimits::default()).unwrap_err();
        assert!(error.contains("unsafe archive entry path"), "{error}");
        assert!(!directory.path().join("evil.txt").exists());
        assert!(!directory.path().parent().unwrap().join("evil.txt").exists());

        let symlink_dir = TempDir::new("extract-symlink");
        let symlink = build_zip(&[(
            "extension/link",
            b"target",
            false,
            (0o120777u32) << 16,
        )]);
        let mut cursor = Cursor::new(symlink);
        let error = extract_vsix(&mut cursor, symlink_dir.path(), &ZipLimits::default()).unwrap_err();
        assert!(error.contains("symbolic link"), "{error}");
    }

    #[test]
    fn extract_vsix_enforces_file_and_archive_limits() {
        let directory = TempDir::new("extract-limit");
        let zip = build_zip(&[
            ("extension/package.json", b"{}", false, 0),
            ("extension/big.txt", b"0123456789", false, 0),
        ]);
        let limits = ZipLimits {
            max_file_bytes: 4,
            ..ZipLimits::default()
        };
        let mut cursor = Cursor::new(zip);
        let error = extract_vsix(&mut cursor, directory.path(), &limits).unwrap_err();
        assert!(error.contains("per-file size limit"), "{error}");

        let limit_dir = TempDir::new("extract-count-limit");
        let zip = build_zip(&[
            ("extension/a.txt", b"a", false, 0),
            ("extension/b.txt", b"b", false, 0),
        ]);
        let limits = ZipLimits {
            max_files: 1,
            ..ZipLimits::default()
        };
        let mut cursor = Cursor::new(zip);
        let error = extract_vsix(&mut cursor, limit_dir.path(), &limits).unwrap_err();
        assert!(error.contains("more than 1 files"), "{error}");
    }

    #[test]
    fn extracted_vsix_reviews_and_installs_as_declarative_package() {
        let root = TempDir::new("remote-install");
        let manifest = r#"{
            "name": "remote-demo",
            "publisher": "acme",
            "displayName": "Remote Demo",
            "description": "Downloaded from the marketplace",
            "version": "1.2.3",
            "main": "./out/extension.js",
            "activationEvents": ["onCommand:acme.hello"],
            "contributes": {
                "commands": [{ "command": "acme.hello", "title": "Hello" }]
            }
        }"#;
        let zip = build_zip(&[
            ("extension/package.json", manifest.as_bytes(), true, 0),
            ("extension/out/extension.js", b"throw new Error('must not run');", false, 0),
        ]);
        let staging = root.path().join("staging");
        fs::create_dir_all(&staging).unwrap();
        let mut cursor = Cursor::new(zip);
        extract_vsix(&mut cursor, &staging, &ZipLimits::default()).unwrap();
        let mut registry =
            crate::extensions::registry::ExtensionRegistry::new(root.path().join("extensions"));
        registry.load();
        let review = registry.review_package(&staging).unwrap();
        assert_eq!(review.manifest.id(), "acme.remote-demo");
        assert!(review.warnings.iter().any(|warning| warning.contains("JavaScript")));
        assert!(review.manifest.main.is_none());
        assert!(
            review
                .manifest
                .contributes
                .commands
                .iter()
                .any(|command| command.command == "acme.hello")
        );
        registry.install(&staging, true, false).unwrap();
        let installed = registry.get("acme.remote-demo").expect("installed package");
        assert_eq!(installed.version(), "1.2.3");
        assert!(installed.path.join("out/extension.js").is_file());
        assert!(
            registry
                .active_manifests(true)
                .iter()
                .any(|extension| extension.id() == "acme.remote-demo")
        );
    }

    fn build_zip(entries: &[(&str, &[u8], bool, u32)]) -> Vec<u8> {
        let mut output = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflated, external_attrs) in entries {
            let name_bytes = name.as_bytes();
            let crc = crc32fast::hash(data);
            let method: u16 = if *deflated { 8 } else { 0 };
            let compressed = if *deflated {
                let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(data).unwrap();
                encoder.finish().unwrap()
            } else {
                data.to_vec()
            };
            let local_offset = output.len() as u32;
            push_u32(&mut output, 0x0403_4b50);
            push_u16(&mut output, 20);
            push_u16(&mut output, 0);
            push_u16(&mut output, method);
            push_u16(&mut output, 0);
            push_u16(&mut output, 0);
            push_u32(&mut output, crc);
            push_u32(&mut output, compressed.len() as u32);
            push_u32(&mut output, data.len() as u32);
            push_u16(&mut output, name_bytes.len() as u16);
            push_u16(&mut output, 0);
            output.extend_from_slice(name_bytes);
            output.extend_from_slice(&compressed);

            push_u32(&mut central, 0x0201_4b50);
            push_u16(&mut central, 20);
            push_u16(&mut central, 20);
            push_u16(&mut central, 0);
            push_u16(&mut central, method);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u32(&mut central, crc);
            push_u32(&mut central, compressed.len() as u32);
            push_u32(&mut central, data.len() as u32);
            push_u16(&mut central, name_bytes.len() as u16);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u32(&mut central, *external_attrs);
            push_u32(&mut central, local_offset);
            central.extend_from_slice(name_bytes);
        }
        let cd_offset = output.len() as u32;
        let cd_size = central.len() as u32;
        output.extend_from_slice(&central);
        push_u32(&mut output, 0x0605_4b50);
        push_u16(&mut output, 0);
        push_u16(&mut output, 0);
        push_u16(&mut output, entries.len() as u16);
        push_u16(&mut output, entries.len() as u16);
        push_u32(&mut output, cd_size);
        push_u32(&mut output, cd_offset);
        push_u16(&mut output, 0);
        output
    }

    fn push_u16(output: &mut Vec<u8>, value: u16) {
        output.extend_from_slice(&value.to_le_bytes());
    }

    fn push_u32(output: &mut Vec<u8>, value: u32) {
        output.extend_from_slice(&value.to_le_bytes());
    }
}
