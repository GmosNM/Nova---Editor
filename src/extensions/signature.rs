use std::collections::BTreeMap;
use std::path::Path;

use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SIGNATURE_FILE: &str = "extension.sig";
pub const OFFICIAL_EXTENSION_PUBLIC_KEY: &str =
    "2a0ca3dc4851619c8221f4b7ed75dbfe7c3a62e940638e8583141db99e28f807";
pub const OFFICIAL_EXTENSION_SIGNER: &str = "Nova Extensions";
const SIGNATURE_ALGORITHM: &str = "ed25519";
const MAX_PACKAGE_FILES: usize = 4096;
const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignatureMetadata {
    pub algorithm: String,
    pub key_id: String,
    pub public_key: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureStatus {
    SignedTrusted { key_id: String, signer: Option<String> },
    SignedUntrusted { key_id: String },
    Invalid(String),
    Unsigned,
}

impl SignatureStatus {
    pub fn label(&self) -> String {
        match self {
            Self::SignedTrusted { signer, key_id } => match signer {
                Some(name) => format!("Signed by trusted key `{name}` ({key_id})"),
                None => format!("Signed by trusted key {key_id}"),
            },
            Self::SignedUntrusted { key_id } => format!("Signed by untrusted key {key_id}"),
            Self::Invalid(reason) => format!("Invalid signature: {reason}"),
            Self::Unsigned => "Unsigned package".to_string(),
        }
    }

    pub fn installable(&self, allow_unsigned: bool) -> bool {
        match self {
            Self::SignedTrusted { .. } => true,
            Self::Unsigned => allow_unsigned,
            Self::SignedUntrusted { .. } | Self::Invalid(_) => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TrustStore {
    #[serde(default)]
    pub keys: BTreeMap<String, TrustedKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedKey {
    pub public_key: String,
    #[serde(default)]
    pub name: String,
}

impl TrustStore {
    /// Built-in trust anchors for official Nova extension packages.
    pub fn with_builtin_keys() -> Self {
        let mut store = Self::default();
        let _ = store.trust(OFFICIAL_EXTENSION_PUBLIC_KEY, OFFICIAL_EXTENSION_SIGNER);
        store
    }

    pub fn load(path: &Path) -> Self {
        let mut store = Self::with_builtin_keys();
        if let Ok(bytes) = std::fs::read(path)
            && let Ok(user) = serde_json::from_slice::<Self>(&bytes)
        {
            for (key_id, key) in user.keys {
                store.keys.entry(key_id).or_insert(key);
            }
        }
        store
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn trust(&mut self, public_key_hex: &str, name: &str) -> Result<String, String> {
        let key = decode_hex(public_key_hex.trim())
            .ok_or_else(|| "public key must be hex encoded".to_string())?;
        if key.len() != 32 {
            return Err("Ed25519 public keys are 32 bytes".to_string());
        }
        let key_id = key_id_for(&key);
        self.keys.insert(
            key_id.clone(),
            TrustedKey {
                public_key: encode_hex(&key),
                name: name.to_string(),
            },
        );
        Ok(key_id)
    }

    pub fn get(&self, key_id: &str) -> Option<&TrustedKey> {
        self.keys.get(key_id)
    }
}

pub fn key_id_for(public_key: &[u8]) -> String {
    let digest = Sha256::digest(public_key);
    encode_hex(&digest[..8])
}

pub const PRIVATE_KEY_PREFIX: &str = "nova-ed25519-pkcs8:";

pub fn generate_identity() -> Result<(String, String, String), String> {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "rng failure".to_string())?;
    let pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| e.to_string())?;
    let public = pair.public_key().as_ref().to_vec();
    let public_hex = encode_hex(&public);
    let key_id = key_id_for(&public);
    let private = format!("{PRIVATE_KEY_PREFIX}{}", encode_hex(pkcs8.as_ref()));
    Ok((private, public_hex, key_id))
}

fn keypair_from_private(private: &str) -> Result<Ed25519KeyPair, String> {
    let Some(hex) = private.trim().strip_prefix(PRIVATE_KEY_PREFIX) else {
        return Err("unsupported private key format".to_string());
    };
    let bytes = decode_hex(hex).ok_or_else(|| "private key is not valid hex".to_string())?;
    Ed25519KeyPair::from_pkcs8(&bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
pub fn public_key_for_private(private: &str) -> Result<String, String> {
    let pair = keypair_from_private(private)?;
    Ok(encode_hex(pair.public_key().as_ref()))
}

pub fn sign_package_with_private(root: &Path, private_key: &str) -> Result<SignatureMetadata, String> {
    let pair = keypair_from_private(private_key)?;
    let public = pair.public_key().as_ref().to_vec();
    let digest = package_digest(root)?;
    let signature = pair.sign(digest.as_bytes());
    let metadata = SignatureMetadata {
        algorithm: SIGNATURE_ALGORITHM.to_string(),
        key_id: key_id_for(&public),
        public_key: encode_hex(&public),
        signature: encode_hex(signature.as_ref()),
    };
    let json = serde_json::to_vec_pretty(&metadata).map_err(|e| e.to_string())?;
    std::fs::write(root.join(SIGNATURE_FILE), json).map_err(|e| e.to_string())?;
    Ok(metadata)
}

pub fn sign_bytes_with_private(
    private_key: &str,
    message: &[u8],
) -> Result<SignatureMetadata, String> {
    let pair = keypair_from_private(private_key)?;
    let public = pair.public_key().as_ref().to_vec();
    let signature = pair.sign(message);
    Ok(SignatureMetadata {
        algorithm: SIGNATURE_ALGORITHM.to_string(),
        key_id: key_id_for(&public),
        public_key: encode_hex(&public),
        signature: encode_hex(signature.as_ref()),
    })
}

pub fn verify_bytes(
    public_key_hex: &str,
    message: &[u8],
    signature_hex: &str,
) -> Result<(), String> {
    let public_key = decode_hex(public_key_hex).ok_or_else(|| "public key is not hex".to_string())?;
    let signature = decode_hex(signature_hex).ok_or_else(|| "signature is not hex".to_string())?;
    if public_key.len() != 32 || signature.len() != 64 {
        return Err("unexpected key or signature length".to_string());
    }
    UnparsedPublicKey::new(&ED25519, &public_key)
        .verify(message, &signature)
        .map_err(|_| "signature does not match the signed data".to_string())
}

pub fn verify_metadata(message: &[u8], metadata: &SignatureMetadata) -> Result<(), String> {
    if metadata.algorithm != SIGNATURE_ALGORITHM {
        return Err(format!(
            "unsupported signature algorithm `{}`",
            metadata.algorithm
        ));
    }
    let public_key = decode_hex(&metadata.public_key)
        .ok_or_else(|| "public key is not hex".to_string())?;
    if key_id_for(&public_key) != metadata.key_id {
        return Err("key id does not match public key".to_string());
    }
    verify_bytes(&metadata.public_key, message, &metadata.signature)
}

pub fn package_digest(root: &Path) -> Result<String, String> {
    let root = std::fs::canonicalize(root).map_err(|e| format!("package root: {e}"))?;
    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    collect_files(&root, Path::new(""), &mut files, &mut total_bytes)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = Sha256::new();
    hasher.update(b"nova-extension-package-v1\0");
    for (relative, path) in files {
        let contents = std::fs::read(&path).map_err(|e| format!("read {relative}: {e}"))?;
        hasher.update((relative.len() as u64).to_le_bytes());
        hasher.update(relative.as_bytes());
        hasher.update((contents.len() as u64).to_le_bytes());
        hasher.update(&contents);
    }
    Ok(encode_hex(&hasher.finalize()))
}

fn collect_files(
    root: &Path,
    relative: &Path,
    files: &mut Vec<(String, std::path::PathBuf)>,
    total_bytes: &mut u64,
) -> Result<(), String> {
    let dir = root.join(relative);
    let read_dir = std::fs::read_dir(&dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    for entry in read_dir {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str == "target" {
            continue;
        }
        let child_relative = relative.join(&name);
        if file_type.is_symlink() {
            return Err(format!("symlinks are not allowed in extension packages: {}", child_relative.display()));
        }
        if file_type.is_dir() {
            collect_files(root, &child_relative, files, total_bytes)?;
        } else if file_type.is_file() {
            if name_str == SIGNATURE_FILE && relative.as_os_str().is_empty() {
                continue;
            }
            let metadata = entry.metadata().map_err(|e| e.to_string())?;
            *total_bytes = total_bytes.saturating_add(metadata.len());
            if *total_bytes > MAX_PACKAGE_BYTES {
                return Err("extension package exceeds the 64 MiB limit".to_string());
            }
            if files.len() >= MAX_PACKAGE_FILES {
                return Err("extension package has too many files".to_string());
            }
            let normalized = child_relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            files.push((normalized, entry.path()));
        } else {
            return Err(format!("unsupported file type in package: {}", child_relative.display()));
        }
    }
    Ok(())
}

pub fn verify_package(root: &Path, trust: &TrustStore) -> SignatureStatus {
    let sig_path = root.join(SIGNATURE_FILE);
    let bytes = match std::fs::read(&sig_path) {
        Ok(bytes) => bytes,
        Err(_) => return SignatureStatus::Unsigned,
    };
    let metadata: SignatureMetadata = match serde_json::from_slice(&bytes) {
        Ok(metadata) => metadata,
        Err(err) => return SignatureStatus::Invalid(format!("malformed signature file: {err}")),
    };
    if metadata.algorithm != SIGNATURE_ALGORITHM {
        return SignatureStatus::Invalid(format!(
            "unsupported signature algorithm `{}`",
            metadata.algorithm
        ));
    }
    let Some(public_key) = decode_hex(&metadata.public_key) else {
        return SignatureStatus::Invalid("public key is not hex".to_string());
    };
    let Some(signature) = decode_hex(&metadata.signature) else {
        return SignatureStatus::Invalid("signature is not hex".to_string());
    };
    if public_key.len() != 32 || signature.len() != 64 {
        return SignatureStatus::Invalid("unexpected key or signature length".to_string());
    }
    let computed_key_id = key_id_for(&public_key);
    if computed_key_id != metadata.key_id {
        return SignatureStatus::Invalid("key id does not match public key".to_string());
    }
    let digest = match package_digest(root) {
        Ok(digest) => digest,
        Err(err) => return SignatureStatus::Invalid(err),
    };
    if UnparsedPublicKey::new(&ED25519, &public_key)
        .verify(digest.as_bytes(), &signature)
        .is_err()
    {
        return SignatureStatus::Invalid(
            "package contents do not match the signed digest".to_string(),
        );
    }
    match trust.get(&metadata.key_id) {
        Some(key) => {
            if key.public_key.eq_ignore_ascii_case(&metadata.public_key) {
                SignatureStatus::SignedTrusted {
                    key_id: metadata.key_id,
                    signer: if key.name.is_empty() { None } else { Some(key.name.clone()) },
                }
            } else {
                SignatureStatus::Invalid("trusted key material mismatch".to_string())
            }
        }
        None => SignatureStatus::SignedUntrusted { key_id: metadata.key_id },
    }
}

pub fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let text = text.trim();
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nova_sig_{}_{}",
            name,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn signed_package_verifies_and_tampering_is_detected() {
        let dir = temp_dir("tamper");
        std::fs::write(dir.join("extension.json"), "{\"name\":\"demo\"}").unwrap();
        let (private, public, key_id) = generate_identity().unwrap();
        let metadata = sign_package_with_private(&dir, &private).unwrap();
        assert_eq!(metadata.key_id, key_id);

        let mut trust = TrustStore::default();
        assert!(matches!(
            verify_package(&dir, &trust),
            SignatureStatus::SignedUntrusted { .. }
        ));
        let trusted_id = trust.trust(&public, "Test Signer").unwrap();
        assert_eq!(trusted_id, key_id);
        match verify_package(&dir, &trust) {
            SignatureStatus::SignedTrusted { signer, .. } => {
                assert_eq!(signer.as_deref(), Some("Test Signer"))
            }
            other => panic!("expected trusted signature, got {other:?}"),
        }

        std::fs::write(dir.join("extension.json"), "{\"name\":\"tampered\"}").unwrap();
        assert!(matches!(
            verify_package(&dir, &trust),
            SignatureStatus::Invalid(_)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsigned_packages_are_marked_unsigned() {
        let dir = temp_dir("unsigned");
        std::fs::write(dir.join("extension.json"), "{}").unwrap();
        assert_eq!(verify_package(&dir, &TrustStore::default()), SignatureStatus::Unsigned);
        assert!(!SignatureStatus::Unsigned.installable(false));
        assert!(SignatureStatus::Unsigned.installable(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builtin_trust_store_trusts_official_signed_examples() {
        let store = TrustStore::with_builtin_keys();
        let key_id = key_id_for(&decode_hex(OFFICIAL_EXTENSION_PUBLIC_KEY).unwrap());
        assert_eq!(key_id, "fb011b4c2e2b9bda");
        assert_eq!(
            store.get(&key_id).map(|key| key.name.as_str()),
            Some(OFFICIAL_EXTENSION_SIGNER)
        );
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/extensions");
        let mut packages = 0;
        for entry in std::fs::read_dir(&examples).unwrap() {
            let path = entry.unwrap().path();
            if !path.join("extension.json").is_file() {
                continue;
            }
            packages += 1;
            match verify_package(&path, &store) {
                SignatureStatus::SignedTrusted {
                    key_id: actual,
                    signer,
                } => {
                    assert_eq!(actual, key_id, "{}", path.display());
                    assert_eq!(signer.as_deref(), Some(OFFICIAL_EXTENSION_SIGNER));
                }
                other => panic!("{} is not trusted: {other:?}", path.display()),
            }
        }
        assert!(packages >= 7, "expected at least 7 official example packages");
    }
}
