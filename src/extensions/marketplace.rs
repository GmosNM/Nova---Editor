use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use crc32fast::Hasher;
use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};

const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_STDERR_BYTES: u64 = 64 * 1024;
const MAX_CENTRAL_DIRECTORY_BYTES: u64 = 16 * 1024 * 1024;
const DOWNLOAD_TIMEOUT_SECS: u64 = 120;
const CONNECT_TIMEOUT_SECS: u64 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RemoteExtensionSource {
    #[default]
    NovaCatalog,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RemoteSearchResult {
    pub total: u64,
    pub entries: Vec<RemoteExtension>,
    pub has_more: bool,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteLanguage {
    pub id: String,
    pub label: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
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
    pub downloads: u64,
    pub rating: f32,
    pub rating_count: u64,
    pub verified: bool,
    pub community: bool,
    pub categories: Vec<String>,
    pub languages: Vec<RemoteLanguage>,
    pub download_url: String,
    pub sha256: Option<String>,
    pub icon_url: Option<String>,
    pub screenshots: Vec<String>,
    pub source: RemoteExtensionSource,
}

impl RemoteExtension {
    pub fn source_label(&self) -> &'static str {
        "Nova catalog"
    }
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

fn safe_remote_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 120
        && id.contains('.')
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

pub(crate) fn https_host(url: &str) -> Option<String> {
    if url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    if host.is_empty()
        || host
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
        || host.contains("..")
        || host.starts_with('.')
        || host.ends_with('.')
    {
        return None;
    }
    Some(host)
}

pub(crate) fn is_github_pages_host(host: &str) -> bool {
    let Some(prefix) = host.strip_suffix(".github.io") else {
        return false;
    };
    !prefix.is_empty()
        && !prefix.starts_with('.')
        && !prefix.ends_with('.')
        && !prefix.contains("..")
        && prefix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

pub(crate) fn is_allowed_github_pages_url(url: &str) -> bool {
    https_host(url).is_some_and(|host| is_github_pages_host(&host))
}

pub(crate) fn is_allowed_github_release_url(url: &str) -> bool {
    let Some(host) = https_host(url) else {
        return false;
    };
    if host != "github.com" {
        return false;
    }
    let rest = url
        .strip_prefix("https://github.com/")
        .unwrap_or_default();
    if rest.is_empty() || rest.contains(['?', '#']) {
        return false;
    }
    let segments: Vec<&str> = rest.split('/').collect();
    if segments.len() < 6 {
        return false;
    }
    let safe_segment = |value: &str| {
        !value.is_empty()
            && value.len() <= 128
            && value != "."
            && value != ".."
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    safe_segment(segments[0])
        && safe_segment(segments[1])
        && segments[2] == "releases"
        && segments[3] == "download"
        && safe_segment(segments[4])
        && segments[5..].iter().all(|segment| safe_segment(segment))
}

pub(crate) fn is_allowed_catalog_download_url(url: &str) -> bool {
    is_allowed_github_release_url(url) || is_allowed_github_pages_url(url)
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

pub(crate) fn run_curl(
    args: &[String],
    body: Option<&[u8]>,
    max_output: usize,
    label: &str,
) -> Result<Vec<u8>, String> {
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
        .map_err(|error| format!("could not start curl for {label}: {error}"))?;
    if let Some(body) = body {
        let Some(mut stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{label} request stdin was unavailable"));
        };
        if let Err(error) = stdin.write_all(body) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("could not send {label} request: {error}"));
        }
    }
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{label} response stdout was unavailable"));
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{label} response stderr was unavailable"));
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
        return Err(format!("could not read {label} response: {error}"));
    }
    if output.len() > max_output {
        let _ = child.kill();
        let _ = child.wait();
        let _ = stderr_reader.join();
        return Err(format!("{label} response exceeded the size limit"));
    }
    let status = child
        .wait()
        .map_err(|error| format!("waiting for {label} request failed: {error}"))?;
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if detail.is_empty() {
            format!("{label} request failed with {status}")
        } else {
            format!("{label} request failed: {detail}")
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
            "package id `{}` is not a safe extension id",
            extension.id
        ));
    }
    if !safe_version_label(&extension.version) {
        return Err(format!(
            "{}: version `{}` is not a safe version label",
            extension.id, extension.version
        ));
    }
    if !is_allowed_catalog_download_url(&extension.download_url) {
        return Err(format!(
            "{}: download URL must be hosted on GitHub Releases or a GitHub Pages host",
            extension.id
        ));
    }
    let Some(expected_sha256) = extension.sha256.as_deref() else {
        return Err(format!(
            "{}: catalog package is missing a SHA256 checksum",
            extension.id
        ));
    };
    let downloads = registry_root.join("downloads");
    fs::create_dir_all(&downloads)
        .map_err(|error| format!("could not create extension download directory: {error}"))?;
    let suffix = format!("{}-{}", extension.id, extension.version);
    let staging = downloads.join(format!("{suffix}-{}", std::process::id()));
    let archive = downloads.join(format!(".nova-{suffix}-{}.novaext", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(&archive);
    fs::create_dir_all(&staging)
        .map_err(|error| format!("could not create extension staging directory: {error}"))?;
    let result = (|| -> Result<(), String> {
        download_package(
            &extension.download_url,
            &archive,
            expected_sha256,
            MAX_PACKAGE_BYTES,
        )?;
        let mut file = File::open(&archive)
            .map_err(|error| format!("could not open downloaded extension package: {error}"))?;
        extract_package(&mut file, &staging, &ZipLimits::default())
            .map_err(|error| format!("{}: invalid extension package: {error}", extension.id))?;
        if !staging.join("extension.json").is_file() {
            return Err(format!(
                "{}: downloaded package did not contain extension.json at the package root",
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

fn download_package(
    url: &str,
    destination: &Path,
    expected_sha256: &str,
    max_bytes: u64,
) -> Result<(), String> {
    if !is_allowed_catalog_download_url(url) {
        return Err("download URL must be hosted on GitHub Releases or a GitHub Pages host".to_string());
    }
    let mut output = File::create(destination)
        .map_err(|error| format!("could not create extension package download file: {error}"))?;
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
            return Err(format!("could not start curl for extension package download: {error}"));
        }
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_file(destination);
        return Err("extension package download stdout was unavailable".to_string());
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        let _ = fs::remove_file(destination);
        return Err("extension package download stderr was unavailable".to_string());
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
                    failure = Some("extension package download exceeded the 128 MiB limit".to_string());
                    break;
                }
                hasher.update(&buffer[..count]);
                if let Err(error) = output.write_all(&buffer[..count]) {
                    failure = Some(format!("could not write extension package download: {error}"));
                    break;
                }
            }
            Err(error) => {
                failure = Some(format!("could not read extension package download: {error}"));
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
            return Err(format!("waiting for extension package download failed: {error}"));
        }
    };
    if !status.success() {
        let _ = fs::remove_file(destination);
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        return Err(if detail.is_empty() {
            format!("extension package download failed with {status}")
        } else {
            format!("extension package download failed: {detail}")
        });
    }
    if total == 0 {
        let _ = fs::remove_file(destination);
        return Err("extension package download was empty".to_string());
    }
    let actual_hex = hex_encode(hasher.finalize().as_slice());
    if !actual_hex.eq_ignore_ascii_case(expected_sha256) {
        let _ = fs::remove_file(destination);
        return Err(format!(
            "extension package checksum mismatch (expected {expected_sha256}, got {actual_hex})"
        ));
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
    max_path_bytes: usize,
) -> Result<Option<PathBuf>, String> {
    if name.ends_with('/') {
        return Ok(None);
    }
    let relative = name;
    if relative.len() > max_path_bytes {
        return Err(format!("archive entry path is too long: `{name}`"));
    }
    let mut path = PathBuf::new();
    for component in relative.split('/') {
        if component == ".git" || component == "target" {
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
            matches!(name.as_ref(), ".git" | "target")
        }
        _ => false,
    })
}

pub fn extract_package<R: Read + Seek>(
    reader: &mut R,
    destination: &Path,
    limits: &ZipLimits,
) -> Result<(), String> {
    let file_len = reader
        .seek(SeekFrom::End(0))
        .map_err(|error| format!("could not measure package archive: {error}"))?;
    if file_len < 22 {
        return Err("file is not a ZIP archive".to_string());
    }
    let tail_len = file_len.min(22 + 65535 + 20) as usize;
    let tail_start = file_len - tail_len as u64;
    reader
        .seek(SeekFrom::Start(tail_start))
        .map_err(|error| format!("could not seek package archive: {error}"))?;
    let mut tail = vec![0u8; tail_len];
    reader
        .read_exact(&mut tail)
        .map_err(|error| format!("could not read package archive: {error}"))?;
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
        .map_err(|error| format!("could not seek package archive central directory: {error}"))?;
    let mut central = vec![0u8; cd_size as usize];
    reader
        .read_exact(&mut central)
        .map_err(|error| format!("could not read package archive central directory: {error}"))?;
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
    let mut file_count = 0usize;
    let mut total_bytes = 0u64;
    for entry in &entries {
        let file_type = (entry.external_attrs >> 16) & 0o170000;
        if file_type == 0o120000 {
            return Err(format!("symbolic link entries are not allowed: `{}`", entry.name));
        }
        let Some(relative) = relative_extract_path(&entry.name, limits.max_path_bytes)? else {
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
    fn download_url_allowlist_rejects_untrusted_hosts_and_http() {
        assert!(is_allowed_catalog_download_url(
            "https://github.com/GmosNM/Nova---Editor/releases/download/extensions-v1/nova.rust-1.0.0.novaext"
        ));
        assert!(is_allowed_catalog_download_url(
            "https://gmosnm.github.io/Nova---Editor/extensions/nova.rust-1.0.0.novaext"
        ));
        assert!(!is_allowed_catalog_download_url("http://github.com/a/b/releases/download/t/x.novaext"));
        assert!(!is_allowed_catalog_download_url("https://evil.example.com/x.novaext"));
        assert!(!is_allowed_catalog_download_url("https://user@github.com/a/b/releases/download/t/x.novaext"));
        assert!(!is_allowed_catalog_download_url("https://github.com:443/a/b/releases/download/t/x.novaext"));
        assert!(!is_allowed_catalog_download_url("ftp://github.com/a/b/releases/download/t/x.novaext"));
    }

    #[test]
    fn sha256_hex_matches_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn download_rejects_untrusted_or_unchecksummed_packages() {
        let root = TempDir::new("download-reject");
        let mut entry = RemoteExtension {
            id: "acme.demo".into(),
            publisher: "acme".into(),
            publisher_display: "acme".into(),
            name: "demo".into(),
            display_name: "Demo".into(),
            description: String::new(),
            version: "1.0.0".into(),
            installs: 0,
            downloads: 0,
            rating: 0.0,
            rating_count: 0,
            verified: false,
            community: false,
            categories: Vec::new(),
            languages: Vec::new(),
            download_url: "https://evil.example.com/demo.novaext".into(),
            sha256: Some("ab".repeat(32)),
            icon_url: None,
            screenshots: Vec::new(),
            source: RemoteExtensionSource::NovaCatalog,
        };
        let error = download_and_extract(&entry, root.path()).unwrap_err();
        assert!(error.contains("GitHub Releases"), "{error}");
        entry.download_url =
            "https://github.com/GmosNM/Nova---Editor/releases/download/extensions-v1/acme.demo-1.0.0.novaext"
                .into();
        entry.sha256 = None;
        let error = download_and_extract(&entry, root.path()).unwrap_err();
        assert!(error.contains("SHA256"), "{error}");
    }

    #[test]
    fn extract_package_preserves_root_files_and_node_modules() {
        let directory = TempDir::new("extract-ok");
        let zip = build_zip(&[
            ("extension.json", br#"{"name":"demo"}"#, false, 0),
            ("themes/dark.json", b"{\"colors\":{}}", true, 0),
            ("node_modules/pkg/index.js", b"module.exports = 1;", false, 0),
            (".git/config", b"ignored", false, 0),
            ("target/debug/out", b"ignored", false, 0),
        ]);
        let mut cursor = Cursor::new(zip);
        extract_package(&mut cursor, directory.path(), &ZipLimits::default()).unwrap();
        assert_eq!(
            fs::read_to_string(directory.path().join("extension.json")).unwrap(),
            r#"{"name":"demo"}"#
        );
        assert_eq!(
            fs::read_to_string(directory.path().join("themes/dark.json")).unwrap(),
            "{\"colors\":{}}"
        );
        assert_eq!(
            fs::read_to_string(directory.path().join("node_modules/pkg/index.js")).unwrap(),
            "module.exports = 1;"
        );
        assert!(!directory.path().join(".git").exists());
        assert!(!directory.path().join("target").exists());
    }

    #[test]
    fn extract_package_rejects_traversal_and_symlinks() {
        let directory = TempDir::new("extract-unsafe");
        let traversal = build_zip(&[
            ("extension.json", b"{}", false, 0),
            ("../evil.txt", b"evil", false, 0),
        ]);
        let mut cursor = Cursor::new(traversal);
        let error = extract_package(&mut cursor, directory.path(), &ZipLimits::default()).unwrap_err();
        assert!(error.contains("unsafe archive entry path"), "{error}");
        assert!(!directory.path().join("evil.txt").exists());
        assert!(!directory.path().parent().unwrap().join("evil.txt").exists());

        let symlink_dir = TempDir::new("extract-symlink");
        let symlink = build_zip(&[("link", b"target", false, (0o120777u32) << 16)]);
        let mut cursor = Cursor::new(symlink);
        let error = extract_package(&mut cursor, symlink_dir.path(), &ZipLimits::default()).unwrap_err();
        assert!(error.contains("symbolic link"), "{error}");
    }

    #[test]
    fn extract_package_enforces_file_and_archive_limits() {
        let directory = TempDir::new("extract-limit");
        let zip = build_zip(&[
            ("extension.json", b"{}", false, 0),
            ("big.txt", b"0123456789", false, 0),
        ]);
        let limits = ZipLimits {
            max_file_bytes: 4,
            ..ZipLimits::default()
        };
        let mut cursor = Cursor::new(zip);
        let error = extract_package(&mut cursor, directory.path(), &limits).unwrap_err();
        assert!(error.contains("per-file size limit"), "{error}");

        let limit_dir = TempDir::new("extract-count-limit");
        let zip = build_zip(&[("a.txt", b"a", false, 0), ("b.txt", b"b", false, 0)]);
        let limits = ZipLimits {
            max_files: 1,
            ..ZipLimits::default()
        };
        let mut cursor = Cursor::new(zip);
        let error = extract_package(&mut cursor, limit_dir.path(), &limits).unwrap_err();
        assert!(error.contains("more than 1 files"), "{error}");
    }

    #[test]
    fn extracted_novaext_reviews_and_installs_as_native_package() {
        let root = TempDir::new("remote-install");
        let manifest = r#"{
            "name": "remote-demo",
            "publisher": "acme",
            "displayName": "Remote Demo",
            "description": "Downloaded from the Nova catalog",
            "version": "1.2.3",
            "apiVersion": 2,
            "main": "./out/extension.js",
            "capabilities": ["workspaceRead", "ui"],
            "activationEvents": ["onCommand:acme.hello"],
            "contributes": {
                "commands": [{ "command": "acme.hello", "title": "Hello" }]
            }
        }"#;
        let zip = build_zip(&[
            ("extension.json", manifest.as_bytes(), true, 0),
            ("out/extension.js", b"throw new Error('must not run');", false, 0),
        ]);
        let staging = root.path().join("staging");
        fs::create_dir_all(&staging).unwrap();
        let mut cursor = Cursor::new(zip);
        extract_package(&mut cursor, &staging, &ZipLimits::default()).unwrap();
        let mut registry =
            crate::extensions::registry::ExtensionRegistry::new(root.path().join("extensions"));
        registry.load();
        let review = registry.review_package(&staging).unwrap();
        assert_eq!(review.manifest.id(), "acme.remote-demo");
        assert_eq!(review.manifest.main.as_deref(), Some("./out/extension.js"));
        assert!(review.manifest.has_capability(crate::extensions::manifest::Capability::WorkspaceRead));
        assert!(review.manifest.has_capability(crate::extensions::manifest::Capability::Ui));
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
