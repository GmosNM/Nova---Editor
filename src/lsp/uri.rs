use super::*;

pub(crate) fn path_to_uri(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path_to_uri_lexical(&path)
}

pub(crate) fn path_to_uri_lexical(path: &Path) -> String {
    let path = normalize_windows_extended_path(&path.to_string_lossy()).replace('\\', "/");
    let uri = if path.starts_with("//") {
        format!("file:{path}")
    } else {
        format!("file:///{path}")
    };
    let mut encoded = String::new();
    for byte in uri.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~:/".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    normalize_windows_drive_letter(&encoded)
}

pub(super) fn normalize_windows_extended_path(path: &str) -> String {
    if let Some(unc_path) = path.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{unc_path}")
    } else if let Some(path) = path.strip_prefix("\\\\?\\") {
        path.to_owned()
    } else {
        path.to_owned()
    }
}

pub(super) fn same_uri(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    if left.starts_with("file://") && right.starts_with("file://") && left.eq_ignore_ascii_case(right) {
        return true;
    }
    let left = canonical_uri(left);
    let right = canonical_uri(right);
    if left == right {
        return true;
    }
    left.starts_with("file://") && right.starts_with("file://") && left.eq_ignore_ascii_case(&right)
}

pub(super) fn canonical_uri(uri: &str) -> String {
    match uri_to_path(uri) {
        Some(path) => path_to_uri(&path),
        None => normalize_windows_drive_letter(uri),
    }
}

pub(super) fn normalize_windows_drive_letter(uri: &str) -> String {
    let Some(path) = uri.strip_prefix("file:///") else {
        return uri.to_owned();
    };
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'/' {
        return uri.to_owned();
    }

    let mut normalized = uri.to_owned();
    normalized.replace_range(8..9, &(bytes[0] as char).to_ascii_lowercase().to_string());
    normalized
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let path = uri.strip_prefix("file://")?;
    let decoded = percent_decode(path)?;
    #[cfg(windows)]
    {
        let mut decoded = if let Some(path) = decoded.strip_prefix('/') {
            path.replace('/', "\\")
        } else {
            format!("\\\\{}", decoded.replace('/', "\\"))
        };
        let bytes = decoded.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            decoded.replace_range(0..1, &(bytes[0] as char).to_ascii_uppercase().to_string());
        }
        Some(PathBuf::from(decoded))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from(format!("/{decoded}")))
    }
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}
