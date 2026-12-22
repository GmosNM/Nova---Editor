use std::collections::HashMap;

use serde::Deserialize;

use super::manifest::EXTENSION_API_VERSION;
use super::marketplace::{
    RemoteExtension, RemoteExtensionSource, RemoteLanguage, RemoteSearchResult, https_host,
    is_allowed_catalog_download_url, is_allowed_github_pages_url, is_github_pages_host,
    run_curl,
};

pub const DEFAULT_CATALOG_URL: &str = crate::settings::DEFAULT_EXTENSION_CATALOG_URL;
pub const CATALOG_URL_ENV: &str = "NOVA_EXTENSION_CATALOG_URL";
const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;
const MAX_RELEASES_BYTES: usize = 8 * 1024 * 1024;
const CATALOG_TIMEOUT_SECS: u64 = 20;
const CONNECT_TIMEOUT_SECS: u64 = 10;
const CATALOG_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub struct CatalogDocument {
    pub name: String,
    pub repository: Option<String>,
    pub updated: String,
    pub entries: Vec<RemoteExtension>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawCatalog {
    schema_version: u32,
    name: String,
    repository: String,
    updated: String,
    extensions: Vec<RawCatalogExtension>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawCatalogExtension {
    id: String,
    publisher: String,
    name: String,
    display_name: String,
    description: String,
    version: String,
    categories: Vec<String>,
    tags: Vec<String>,
    icon: String,
    screenshots: Vec<String>,
    downloads: u64,
    rating: f32,
    rating_count: u64,
    verified: bool,
    download_url: String,
    asset: String,
    release_tag: String,
    sha256: String,
    min_api_version: u32,
    featured: bool,
    community: bool,
    languages: Vec<RawCatalogLanguage>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
struct RawCatalogLanguage {
    id: String,
    label: String,
    extensions: Vec<String>,
    filenames: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    assets: Vec<RawReleaseAsset>,
}

#[derive(Debug, Deserialize, Default)]
struct RawReleaseAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    download_count: u64,
}

pub fn configured_catalog_url() -> String {
    std::env::var(CATALOG_URL_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_CATALOG_URL.to_string())
}

pub fn validate_catalog_url(url: &str) -> Result<(), String> {
    let host = https_host(url).ok_or_else(|| "catalog URL must be an HTTPS URL without credentials or a port".to_string())?;
    if !is_github_pages_host(&host) {
        return Err(format!(
            "catalog host `{host}` is not a GitHub Pages host (*.github.io)"
        ));
    }
    Ok(())
}

pub fn fetch_catalog(catalog_url: &str) -> Result<CatalogDocument, String> {
    validate_catalog_url(catalog_url)?;
    let args = vec![
        "-sS".to_string(),
        "-f".to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--connect-timeout".to_string(),
        CONNECT_TIMEOUT_SECS.to_string(),
        "--max-time".to_string(),
        CATALOG_TIMEOUT_SECS.to_string(),
        "-H".to_string(),
        "Accept: application/json".to_string(),
        "-H".to_string(),
        "User-Agent: Nova/0.1".to_string(),
        catalog_url.to_string(),
    ];
    let bytes = run_curl(&args, None, MAX_CATALOG_BYTES, "Nova extension catalog")?;
    let mut document = parse_catalog(&bytes, catalog_url)?;
    if let Some(repository) = document.repository.clone() {
        if let Ok(counts) = fetch_release_counts(&repository) {
            for entry in &mut document.entries {
                if let Some(key) = release_key_from_url(&entry.download_url) {
                    if let Some(count) = counts.get(&key) {
                        entry.downloads = *count;
                    }
                }
            }
        }
    }
    document.entries.sort_by(|left, right| {
        right
            .downloads
            .cmp(&left.downloads)
            .then_with(|| left.display_name.to_ascii_lowercase().cmp(&right.display_name.to_ascii_lowercase()))
    });
    Ok(document)
}

pub fn search(
    catalog_url: &str,
    query: &str,
    page: u32,
    page_size: u32,
) -> Result<RemoteSearchResult, String> {
    let page = page.max(1);
    let page_size = page_size.clamp(1, 50);
    let document = fetch_catalog(catalog_url)?;
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.to_ascii_lowercase())
        .collect();
    let filtered: Vec<RemoteExtension> = document
        .entries
        .into_iter()
        .filter(|entry| {
            if terms.is_empty() {
                return true;
            }
            let language_terms = entry
                .languages
                .iter()
                .flat_map(|language| {
                    std::iter::once(language.label.clone())
                        .chain(std::iter::once(language.id.clone()))
                        .chain(language.extensions.iter().cloned())
                })
                .collect::<Vec<_>>()
                .join(" ");
            let haystack = format!(
                "{} {} {} {} {} {} {}",
                entry.id,
                entry.display_name,
                entry.description,
                entry.publisher_display,
                entry.categories.join(" "),
                entry.name,
                language_terms
            )
            .to_ascii_lowercase();
            terms.iter().all(|term| haystack.contains(term))
        })
        .collect();
    let total = filtered.len() as u64;
    let start = ((page - 1) as usize).saturating_mul(page_size as usize);
    let entries: Vec<RemoteExtension> = filtered
        .into_iter()
        .skip(start)
        .take(page_size as usize)
        .collect();
    let has_more = !entries.is_empty()
        && (start.saturating_add(entries.len())) < total as usize;
    Ok(RemoteSearchResult {
        total,
        entries,
        has_more,
        warnings: document.warnings,
    })
}


pub fn image_url_allowed(url: &str, catalog_url: &str) -> bool {
    let Some(host) = https_host(url) else {
        return false;
    };
    if !is_github_pages_host(&host) {
        return false;
    }
    https_host(catalog_url).is_some_and(|catalog_host| catalog_host == host)
}

pub fn fetch_image(url: &str, catalog_url: &str) -> Result<Vec<u8>, String> {
    if !image_url_allowed(url, catalog_url) {
        return Err("image URL is not hosted on the configured Nova catalog host".to_string());
    }
    let args = vec![
        "-sS".to_string(),
        "-f".to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--connect-timeout".to_string(),
        CONNECT_TIMEOUT_SECS.to_string(),
        "--max-time".to_string(),
        CATALOG_TIMEOUT_SECS.to_string(),
        "-H".to_string(),
        "User-Agent: Nova/0.1".to_string(),
        url.to_string(),
    ];
    run_curl(&args, None, MAX_IMAGE_BYTES, "extension image")
}

const MAX_IMAGE_BYTES: usize = 3 * 1024 * 1024;

pub fn parse_catalog(bytes: &[u8], catalog_url: &str) -> Result<CatalogDocument, String> {
    validate_catalog_url(catalog_url)?;
    let raw: RawCatalog = serde_json::from_slice(bytes)
        .map_err(|error| format!("Nova catalog returned invalid JSON: {error}"))?;
    if raw.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(format!(
            "unsupported Nova catalog schemaVersion {} (expected {CATALOG_SCHEMA_VERSION})",
            raw.schema_version
        ));
    }
    let catalog_host = https_host(catalog_url).unwrap_or_default();
    let repository = {
        let declared = raw.repository.trim().trim_matches('/').to_string();
        if is_safe_repository(&declared) {
            Some(declared)
        } else {
            repository_from_catalog_url(catalog_url)
        }
    };
    let mut warnings = Vec::new();
    let mut entries = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for item in raw.extensions {
        match build_entry(item, catalog_url, &catalog_host, repository.as_deref(), &mut warnings) {
            Some(entry) => {
                if seen.insert(entry.id.clone()) {
                    entries.push(entry);
                } else {
                    warnings.push(format!("duplicate catalog extension `{}` ignored", entry.id));
                }
            }
            None => {}
        }
    }
    Ok(CatalogDocument {
        name: if raw.name.trim().is_empty() {
            "Nova Extensions".to_string()
        } else {
            raw.name.trim().to_string()
        },
        repository,
        updated: raw.updated.trim().to_string(),
        entries,
        warnings,
    })
}

fn build_entry(
    item: RawCatalogExtension,
    catalog_url: &str,
    catalog_host: &str,
    repository: Option<&str>,
    warnings: &mut Vec<String>,
) -> Option<RemoteExtension> {
    let id = item.id.trim().to_ascii_lowercase();
    if !safe_remote_id(&id) {
        warnings.push(format!("catalog entry with invalid id `{}` ignored", item.id));
        return None;
    }
    let (publisher_part, name_part) = id.split_once('.').unwrap_or(("nova", id.as_str()));
    let publisher = if item.publisher.trim().is_empty() {
        publisher_part.to_string()
    } else {
        item.publisher.trim().to_string()
    };
    let name = if item.name.trim().is_empty() {
        name_part.to_string()
    } else {
        item.name.trim().to_string()
    };
    let version = item.version.trim().to_string();
    if !safe_version_label(&version) {
        warnings.push(format!("`{id}`: invalid version `{}` ignored", item.version));
        return None;
    }
    if item.min_api_version > EXTENSION_API_VERSION {
        warnings.push(format!(
            "`{id}` requires extension API v{} (this Nova build supports v{EXTENSION_API_VERSION})",
            item.min_api_version
        ));
        return None;
    }
    let sha256 = item.sha256.trim().to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        warnings.push(format!("`{id}`: missing or invalid sha256 checksum ignored"));
        return None;
    }
    let download_url = if !item.download_url.trim().is_empty() {
        resolve_url(catalog_url, item.download_url.trim())
    } else if let (Some(repo), true) = (repository, safe_version_label(item.release_tag.trim())) {
        let asset = if item.asset.trim().is_empty() {
            format!("{id}-{version}.novaext")
        } else {
            item.asset.trim().to_string()
        };
        if safe_asset_name(&asset) {
            Some(format!(
                "https://github.com/{repo}/releases/download/{}/{}",
                item.release_tag.trim(),
                asset
            ))
        } else {
            None
        }
    } else {
        None
    };
    let Some(download_url) = download_url else {
        warnings.push(format!("`{id}`: missing download URL ignored"));
        return None;
    };
    if !is_allowed_catalog_download_url(&download_url) {
        warnings.push(format!(
            "`{id}`: download URL must be on github.com releases or a GitHub Pages host; entry ignored"
        ));
        return None;
    }
    let icon_url = {
        let icon = item.icon.trim();
        if icon.is_empty() {
            None
        } else {
            resolve_url(catalog_url, icon).filter(|url| catalog_asset_allowed(url, catalog_host, catalog_url))
        }
    };
    let screenshots = item
        .screenshots
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .filter_map(|value| resolve_url(catalog_url, value))
        .filter(|url| catalog_asset_allowed(url, catalog_host, catalog_url))
        .take(8)
        .collect::<Vec<_>>();
    let mut categories = Vec::new();
    for category in item.categories.iter().chain(item.tags.iter()) {
        let trimmed = category.trim();
        if !trimmed.is_empty()
            && trimmed.len() <= 64
            && !categories
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            categories.push(trimmed.to_string());
        }
    }
    categories.truncate(8);
    let display_name = if item.display_name.trim().is_empty() {
        name.clone()
    } else {
        item.display_name.trim().to_string()
    };
    let verified = !item.community && (item.verified || item.featured);
    let publisher_display = if verified {
        "Nova".to_string()
    } else {
        publisher.clone()
    };
    let mut languages: Vec<RemoteLanguage> = Vec::new();
    for raw_language in item.languages.into_iter().take(64) {
        let id = raw_language.id.trim().to_ascii_lowercase();
        if id.is_empty()
            || id.len() > 64
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#'))
        {
            continue;
        }
        if languages.iter().any(|existing| existing.id == id) {
            continue;
        }
        let label = if raw_language.label.trim().is_empty() {
            id.clone()
        } else {
            raw_language.label.trim().chars().take(64).collect()
        };
        let mut extensions: Vec<String> = Vec::new();
        for candidate in raw_language.extensions {
            let normalized = candidate
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
            if normalized.is_empty()
                || normalized.len() > 24
                || !normalized
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#'))
                || extensions.contains(&normalized)
            {
                continue;
            }
            extensions.push(normalized);
            if extensions.len() >= 32 {
                break;
            }
        }
        let mut filenames: Vec<String> = Vec::new();
        for candidate in raw_language.filenames {
            let trimmed = candidate.trim();
            if trimmed.is_empty()
                || trimmed.len() > 128
                || trimmed.chars().any(|c| c.is_control() || c == '/' || c == '\\')
                || filenames
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
            {
                continue;
            }
            filenames.push(trimmed.to_string());
            if filenames.len() >= 32 {
                break;
            }
        }
        if extensions.is_empty() && filenames.is_empty() {
            continue;
        }
        languages.push(RemoteLanguage {
            id,
            label,
            extensions,
            filenames,
        });
    }
    Some(RemoteExtension {
        id,
        publisher,
        publisher_display,
        name,
        display_name,
        description: item.description.trim().to_string(),
        version,
        installs: 0,
        downloads: item.downloads,
        rating: item.rating.clamp(0.0, 5.0),
        rating_count: item.rating_count,
        verified,
        community: item.community,
        categories,
        languages,
        download_url,
        sha256: Some(sha256),
        icon_url,
        screenshots,
        source: RemoteExtensionSource::NovaCatalog,
    })
}

fn catalog_asset_allowed(url: &str, catalog_host: &str, catalog_url: &str) -> bool {
    if !is_allowed_github_pages_url(url) {
        return false;
    }
    let same_host = https_host(url).is_some_and(|host| host == catalog_host);
    same_host || (catalog_host.is_empty() && url == catalog_url)
}

fn resolve_url(base: &str, reference: &str) -> Option<String> {
    if reference.is_empty()
        || reference.len() > 2048
        || reference
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return None;
    }
    if reference.starts_with("https://") {
        return Some(reference.to_string());
    }
    if reference.starts_with("//") || reference.contains("..") || reference.contains(':') {
        return None;
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let Some(scheme_end) = base.find("://") else {
        return None;
    };
    let after_scheme = &base[scheme_end + 3..];
    let Some(path_start) = after_scheme.find('/') else {
        return None;
    };
    let origin = &base[..scheme_end + 3 + path_start];
    if reference.starts_with('/') {
        return Some(format!("{origin}{reference}"));
    }
    let Some(last_slash) = base.rfind('/') else {
        return None;
    };
    if last_slash < scheme_end + 3 + path_start {
        return Some(format!("{origin}/{reference}"));
    }
    Some(format!("{}/{}", &base[..last_slash], reference))
}

fn fetch_release_counts(repository: &str) -> Result<HashMap<String, u64>, String> {
    if !is_safe_repository(repository) {
        return Err("invalid repository name".to_string());
    }
    let url = format!("https://api.github.com/repos/{repository}/releases?per_page=100");
    let args = vec![
        "-sS".to_string(),
        "-f".to_string(),
        "--proto".to_string(),
        "=https".to_string(),
        "--connect-timeout".to_string(),
        CONNECT_TIMEOUT_SECS.to_string(),
        "--max-time".to_string(),
        CATALOG_TIMEOUT_SECS.to_string(),
        "-H".to_string(),
        "Accept: application/vnd.github+json".to_string(),
        "-H".to_string(),
        "User-Agent: Nova/0.1".to_string(),
        url,
    ];
    let bytes = run_curl(&args, None, MAX_RELEASES_BYTES, "GitHub Releases")?;
    parse_release_counts(&bytes)
}

fn parse_release_counts(bytes: &[u8]) -> Result<HashMap<String, u64>, String> {
    let releases: Vec<RawRelease> = serde_json::from_slice(bytes)
        .map_err(|error| format!("GitHub Releases returned invalid JSON: {error}"))?;
    let mut counts = HashMap::new();
    for release in releases {
        let tag = release.tag_name.trim();
        if tag.is_empty() {
            continue;
        }
        for asset in release.assets {
            let name = asset.name.trim();
            if name.is_empty() {
                continue;
            }
            let key = format!("{tag}/{name}");
            let slot = counts.entry(key).or_insert(0u64);
            *slot = slot.saturating_add(asset.download_count);
        }
    }
    Ok(counts)
}

fn release_key_from_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://github.com/")?;
    let segments: Vec<&str> = rest.split('/').collect();
    if segments.len() < 6 || segments[2] != "releases" || segments[3] != "download" {
        return None;
    }
    Some(format!("{}/{}", segments[4], segments[5..].join("/")))
}

fn repository_from_catalog_url(catalog_url: &str) -> Option<String> {
    let host = https_host(catalog_url)?;
    let owner = host.strip_suffix(".github.io")?;
    if owner.is_empty() || owner.contains('.') || !host.ends_with(".github.io") {
        return None;
    }
    let rest = catalog_url.strip_prefix("https://")?;
    let path = rest.split_once('/').map(|(_, path)| path).unwrap_or_default();
    let repo = path.split('/').next()?.trim();
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    if !safe_label(owner) || !safe_label(repo) {
        return None;
    }
    Some(format!("{owner}/{repo}"))
}

fn is_safe_repository(value: &str) -> bool {
    let mut parts = value.split('/');
    matches!((parts.next(), parts.next(), parts.next()), (Some(owner), Some(repo), None) if safe_label(owner) && safe_label(repo))
}

fn safe_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value != "."
        && value != ".."
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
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

fn safe_asset_name(asset: &str) -> bool {
    !asset.is_empty()
        && asset.len() <= 180
        && !asset.contains('/')
        && !asset.contains("..")
        && asset
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": 1,
            "name": "Nova Extensions",
            "repository": "GmosNM/Nova---Editor",
            "updated": "2026-12-22T00:00:00Z",
            "extensions": [
                {
                    "id": "nova.rust",
                    "publisher": "nova",
                    "name": "rust",
                    "displayName": "Rust Tools",
                    "description": "Cargo commands for Rust projects",
                    "version": "1.0.0",
                    "categories": ["Programming Languages"],
                    "tags": ["rust", "cargo"],
                    "languages": [
                        {
                            "id": " Rust ",
                            "label": "Rust",
                            "extensions": [".RS", " rs ", "bad/ext", ""],
                            "filenames": ["Cargo.toml", "cargo.toml"]
                        },
                        { "id": "rust", "label": "Duplicate", "extensions": ["rs"] },
                        { "id": "bad/id", "extensions": ["foo"] },
                        { "id": "empty", "extensions": [""] }
                    ],
                    "icon": "icons/rust.svg",
                    "screenshots": ["screenshots/rust.png"],
                    "releaseTag": "extensions-v1",
                    "asset": "nova.rust-1.0.0.novaext",
                    "sha256": "ab".repeat(32),
                    "verified": true,
                    "minApiVersion": 1
                },
                {
                    "id": "evil.bad",
                    "name": "bad",
                    "version": "1.0.0",
                    "downloadUrl": "https://evil.example.com/bad.novaext",
                    "sha256": "cd".repeat(32)
                },
                {
                    "id": "nova.nochecksum",
                    "name": "nochecksum",
                    "version": "1.0.0",
                    "releaseTag": "extensions-v1",
                    "asset": "nochecksum.novaext"
                }
            ]
        })
    }

    #[test]
    fn parses_catalog_and_resolves_github_release_and_media_urls() {
        let document = parse_catalog(
            fixture().to_string().as_bytes(),
            "https://gmosnm.github.io/Nova---Editor/extensions/index.json",
        )
        .unwrap();
        assert_eq!(document.name, "Nova Extensions");
        assert_eq!(document.repository.as_deref(), Some("GmosNM/Nova---Editor"));
        assert_eq!(document.entries.len(), 1);
        assert!(document.warnings.iter().any(|warning| warning.contains("evil.bad")));
        assert!(
            document
                .warnings
                .iter()
                .any(|warning| warning.contains("nova.nochecksum"))
        );
        let entry = &document.entries[0];
        assert_eq!(entry.id, "nova.rust");
        assert_eq!(entry.source, RemoteExtensionSource::NovaCatalog);
        assert_eq!(
            entry.download_url,
            "https://github.com/GmosNM/Nova---Editor/releases/download/extensions-v1/nova.rust-1.0.0.novaext"
        );
        assert_eq!(
            entry.icon_url.as_deref(),
            Some("https://gmosnm.github.io/Nova---Editor/extensions/icons/rust.svg")
        );
        assert_eq!(
            entry.screenshots,
            vec!["https://gmosnm.github.io/Nova---Editor/extensions/screenshots/rust.png".to_string()]
        );
        assert!(entry.verified);
        assert_eq!(entry.sha256.as_deref(), Some("ab".repeat(32).as_str()));
        assert_eq!(entry.languages.len(), 1);
        let language = &entry.languages[0];
        assert_eq!(language.id, "rust");
        assert_eq!(language.label, "Rust");
        assert_eq!(language.extensions, vec!["rs".to_string()]);
        assert_eq!(language.filenames, vec!["Cargo.toml".to_string()]);
    }

    #[test]
    fn catalog_community_entries_are_never_verified() {
        let value = serde_json::json!({
            "schemaVersion": 1,
            "name": "Nova Extensions",
            "repository": "GmosNM/Nova---Editor",
            "extensions": [{
                "id": "acme.demo",
                "publisher": "acme",
                "name": "demo",
                "displayName": "Demo",
                "version": "1.0.0",
                "releaseTag": "extensions-v1",
                "asset": "acme.demo-1.0.0.novaext",
                "sha256": "ab".repeat(32),
                "verified": true,
                "featured": true,
                "community": true
            }]
        });
        let document = parse_catalog(
            value.to_string().as_bytes(),
            "https://gmosnm.github.io/Nova---Editor/extensions/index.json",
        )
        .unwrap();
        let entry = &document.entries[0];
        assert!(entry.community);
        assert!(!entry.verified);
        assert_eq!(entry.publisher_display, "acme");
    }

    #[test]
    fn rejects_non_github_pages_catalog_hosts() {
        assert!(validate_catalog_url("https://evil.example.com/index.json").is_err());
        assert!(validate_catalog_url("http://gmosnm.github.io/Nova---Editor/extensions/index.json").is_err());
        assert!(validate_catalog_url("https://user@gmosnm.github.io/x/index.json").is_err());
        assert!(validate_catalog_url("https://gmosnm.github.io/Nova---Editor/extensions/index.json").is_ok());
    }

    #[test]
    fn catalog_rejects_media_from_other_hosts() {
        let mut value = fixture();
        value["extensions"][0]["icon"] = serde_json::json!("https://evil.example.com/icon.svg");
        value["extensions"][0]["screenshots"] = serde_json::json!(["//evil.example.com/shot.png"]);
        let document = parse_catalog(
            value.to_string().as_bytes(),
            "https://gmosnm.github.io/Nova---Editor/extensions/index.json",
        )
        .unwrap();
        assert!(document.entries[0].icon_url.is_none());
        assert!(document.entries[0].screenshots.is_empty());
    }

    #[test]
    fn catalog_parses_release_download_counts() {
        let releases = serde_json::json!([
            {
                "tag_name": "extensions-v1",
                "assets": [
                    { "name": "nova.rust-1.0.0.novaext", "download_count": 17 },
                    { "name": "nova.python-1.0.0.novaext", "download_count": 9 }
                ]
            }
        ]);
        let counts = parse_release_counts(releases.to_string().as_bytes()).unwrap();
        assert_eq!(counts.get("extensions-v1/nova.rust-1.0.0.novaext"), Some(&17));
        assert_eq!(counts.get("extensions-v1/nova.python-1.0.0.novaext"), Some(&9));
        assert_eq!(
            release_key_from_url(
                "https://github.com/GmosNM/Nova---Editor/releases/download/extensions-v1/nova.rust-1.0.0.novaext"
            )
            .as_deref(),
            Some("extensions-v1/nova.rust-1.0.0.novaext")
        );
    }

    #[test]
    fn repository_is_derived_from_pages_url_when_missing() {
        assert_eq!(
            repository_from_catalog_url("https://gmosnm.github.io/Nova---Editor/extensions/index.json")
                .as_deref(),
            Some("gmosnm/Nova---Editor")
        );
    }

    #[test]
    fn resolve_url_joins_relative_paths_only() {
        let base = "https://gmosnm.github.io/Nova---Editor/extensions/index.json";
        assert_eq!(
            resolve_url(base, "icons/rust.svg").as_deref(),
            Some("https://gmosnm.github.io/Nova---Editor/extensions/icons/rust.svg")
        );
        assert_eq!(
            resolve_url(base, "https://github.com/a/b/releases/download/t/x.novaext").as_deref(),
            Some("https://github.com/a/b/releases/download/t/x.novaext")
        );
        assert!(resolve_url(base, "../secret").is_none());
        assert!(resolve_url(base, "http://gmosnm.github.io/x").is_none());
        assert!(resolve_url(base, "//evil.example.com/x").is_none());
    }

    #[test]
    fn image_urls_are_limited_to_the_catalog_host() {
        let catalog = "https://gmosnm.github.io/Nova---Editor/extensions/index.json";
        assert!(image_url_allowed(
            "https://gmosnm.github.io/Nova---Editor/extensions/icons/nova.rust-icon.svg",
            catalog
        ));
        assert!(!image_url_allowed(
            "https://otheruser.github.io/Nova---Editor/extensions/icons/x.svg",
            catalog
        ));
        assert!(!image_url_allowed("https://evil.example.com/icon.svg", catalog));
        assert!(!image_url_allowed(
            "http://gmosnm.github.io/Nova---Editor/extensions/icons/x.svg",
            catalog
        ));
    }
}
