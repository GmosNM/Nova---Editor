use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"NOVAPL01";
const TRAILER_LEN: u64 = 56;
const MAX_PAYLOAD_BYTES: u64 = 512 * 1024 * 1024;

struct PayloadTrailer {
    compressed_offset: u64,
    compressed_len: u64,
    uncompressed_len: u64,
    digest: [u8; 32],
}

fn read_trailer(exe: &Path) -> Result<Option<PayloadTrailer>, String> {
    let mut file = File::open(exe)
        .map_err(|error| format!("open {}: {error}", exe.display()))?;
    let file_len = file
        .metadata()
        .map_err(|error| format!("inspect {}: {error}", exe.display()))?
        .len();
    if file_len < TRAILER_LEN {
        return Ok(None);
    }
    file.seek(SeekFrom::End(-(TRAILER_LEN as i64)))
        .map_err(|error| format!("seek {}: {error}", exe.display()))?;
    let mut trailer = [0u8; TRAILER_LEN as usize];
    file.read_exact(&mut trailer)
        .map_err(|error| format!("read {} trailer: {error}", exe.display()))?;
    if &trailer[48..56] != MAGIC {
        return Ok(None);
    }
    let compressed_len = u64::from_le_bytes(trailer[0..8].try_into().unwrap_or_default());
    let uncompressed_len = u64::from_le_bytes(trailer[8..16].try_into().unwrap_or_default());
    let payload_region = file_len - TRAILER_LEN;
    if compressed_len == 0
        || compressed_len > payload_region
        || compressed_len > MAX_PAYLOAD_BYTES
        || uncompressed_len == 0
        || uncompressed_len > MAX_PAYLOAD_BYTES
    {
        return Err("embedded Node.js payload length is invalid".to_owned());
    }
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&trailer[16..48]);
    Ok(Some(PayloadTrailer {
        compressed_offset: payload_region - compressed_len,
        compressed_len,
        uncompressed_len,
        digest,
    }))
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

fn read_payload(exe: &Path, trailer: &PayloadTrailer) -> Result<Vec<u8>, String> {
    let mut file = File::open(exe)
        .map_err(|error| format!("open {}: {error}", exe.display()))?;
    file.seek(SeekFrom::Start(trailer.compressed_offset))
        .map_err(|error| format!("seek embedded Node.js payload: {error}"))?;
    let mut compressed = vec![0u8; trailer.compressed_len as usize];
    file.read_exact(&mut compressed)
        .map_err(|error| format!("read embedded Node.js payload: {error}"))?;
    let mut bytes = Vec::with_capacity(trailer.uncompressed_len as usize);
    DeflateDecoder::new(compressed.as_slice())
        .read_to_end(&mut bytes)
        .map_err(|error| format!("decompress embedded Node.js payload: {error}"))?;
    if bytes.len() as u64 != trailer.uncompressed_len {
        return Err(format!(
            "embedded Node.js payload size mismatch: expected {}, got {}",
            trailer.uncompressed_len,
            bytes.len()
        ));
    }
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    if digest != trailer.digest {
        return Err("embedded Node.js payload checksum mismatch".to_owned());
    }
    Ok(bytes)
}

pub(crate) fn extract_embedded_node_to(
    exe: &Path,
    destination: &Path,
) -> Result<Option<PathBuf>, String> {
    let Some(trailer) = read_trailer(exe)? else {
        return Ok(None);
    };
    let bytes = read_payload(exe, &trailer)?;
    let parent = destination
        .parent()
        .ok_or_else(|| format!("invalid Node.js destination {}", destination.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("create {}: {error}", parent.display()))?;
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("node.exe");
    let temporary = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let _ = fs::remove_file(&temporary);
    fs::write(&temporary, &bytes)
        .map_err(|error| format!("write {}: {error}", temporary.display()))?;
    if destination.exists() {
        fs::remove_file(destination)
            .map_err(|error| format!("replace {}: {error}", destination.display()))?;
    }
    if let Err(error) = fs::rename(&temporary, destination) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("install {}: {error}", destination.display()));
    }
    Ok(Some(destination.to_path_buf()))
}

pub(crate) fn extract_embedded_node(
    exe: &Path,
    data_dir: &Path,
) -> Result<Option<PathBuf>, String> {
    let Some(trailer) = read_trailer(exe)? else {
        return Ok(None);
    };
    let digest = hex_digest(&trailer.digest);
    let version = &digest[..16];
    let node_name = if cfg!(windows) { "node.exe" } else { "node" };
    let runtime_root = data_dir.join("runtime").join("node");
    let destination = runtime_root.join(version).join(node_name);
    if destination
        .metadata()
        .map(|metadata| metadata.len() == trailer.uncompressed_len)
        .unwrap_or(false)
    {
        return Ok(Some(destination));
    }
    let extracted = extract_embedded_node_to(exe, &destination)?;
    if extracted.is_some()
        && let Ok(entries) = fs::read_dir(&runtime_root)
    {
        for entry in entries.flatten() {
            if entry.file_name() != version && entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "nova-node-bundle-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_bundle(path: &Path, node_bytes: &[u8], corrupt_digest: bool) {
        let mut encoded = Vec::new();
        {
            let mut encoder = DeflateEncoder::new(&mut encoded, Compression::fast());
            encoder.write_all(node_bytes).unwrap();
            encoder.finish().unwrap();
        }
        let mut digest: [u8; 32] = Sha256::digest(node_bytes).into();
        if corrupt_digest {
            digest[0] ^= 0xff;
        }
        let mut exe = vec![0x4d, 0x5a, 0x90, 0x00];
        exe.extend_from_slice(&encoded);
        exe.extend_from_slice(&(encoded.len() as u64).to_le_bytes());
        exe.extend_from_slice(&(node_bytes.len() as u64).to_le_bytes());
        exe.extend_from_slice(&digest);
        exe.extend_from_slice(MAGIC);
        fs::write(path, exe).unwrap();
    }

    #[test]
    fn absent_payload_is_ignored() {
        let root = temp_dir("absent");
        let exe = root.join("Nova.exe");
        fs::write(&exe, b"MZ plain executable").unwrap();
        assert!(read_trailer(&exe).unwrap().is_none());
        assert!(extract_embedded_node_to(&exe, &root.join("node.exe"))
            .unwrap()
            .is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn compressed_payload_extracts_and_replaces_stale_versions() {
        let root = temp_dir("extract");
        let exe_one = root.join("Nova-one.exe");
        let exe_two = root.join("Nova-two.exe");
        let data_dir = root.join("data");
        write_bundle(&exe_one, b"node-runtime-one", false);
        write_bundle(&exe_two, b"node-runtime-two", false);

        let first = extract_embedded_node(&exe_one, &data_dir).unwrap().unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"node-runtime-one");
        assert!(first.starts_with(data_dir.join("runtime").join("node")));
        assert_eq!(
            extract_embedded_node(&exe_one, &data_dir).unwrap().unwrap(),
            first
        );

        let second = extract_embedded_node(&exe_two, &data_dir).unwrap().unwrap();
        assert_eq!(fs::read(&second).unwrap(), b"node-runtime-two");
        assert_ne!(first, second);
        assert!(!first.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_payload_is_rejected_without_writing_runtime() {
        let root = temp_dir("corrupt");
        let exe = root.join("Nova.exe");
        write_bundle(&exe, b"node-runtime", true);
        let destination = root.join("node").join("node.exe");
        let error = extract_embedded_node_to(&exe, &destination).unwrap_err();
        assert!(error.contains("checksum mismatch"), "{error}");
        assert!(!destination.exists());
        let _ = fs::remove_dir_all(root);
    }
}
