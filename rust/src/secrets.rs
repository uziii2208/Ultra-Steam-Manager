//! Encrypted secret storage for at-rest credentials.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use thiserror::Error;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const KEY_FILE_NAME: &str = "secrets.key";
const KEYRING_SERVICE: &str = "ultra-steam-manager";
const KEYRING_USER: &str = "vault-key";
const BACKEND_ENV: &str = "USM_VAULT_BACKEND";

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("invalid key")]
    InvalidKey,
    #[error("cryptographic operation failed")]
    Crypto,
    #[error("key unavailable: {0}")]
    KeyUnavailable(String),
    #[error("invalid ciphertext format")]
    InvalidFormat,
}

impl From<std::io::Error> for VaultError {
    fn from(err: std::io::Error) -> Self {
        VaultError::Io(err.to_string())
    }
}

/// Holds the 256-bit AEAD key used to encrypt secrets at rest.
///
/// The key is never exposed or printed through `Debug`.
pub struct SecretVault {
    key: [u8; KEY_LEN],
}

impl SecretVault {
    /// Create a vault backed by an in-memory key.
    pub fn from_key(key: [u8; KEY_LEN]) -> Self {
        Self { key }
    }

    /// Open the vault using the platform Secret Service when available,
    /// falling back to the owner-restricted key file backend.
    ///
    /// Setting `USM_VAULT_BACKEND=file` forces the file backend.
    pub fn open(data_dir: &Path) -> Result<Self, VaultError> {
        let force_file = std::env::var(BACKEND_ENV).ok().as_deref() == Some("file");
        if force_file {
            return Self::open_file_backend(data_dir);
        }

        let entry = match keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
            Ok(entry) => entry,
            Err(_) => return Self::open_file_backend(data_dir),
        };

        match entry.get_password() {
            Ok(password) => {
                let decoded = STANDARD
                    .decode(password.trim())
                    .map_err(|_| VaultError::InvalidKey)?;
                let key: [u8; KEY_LEN] = decoded.try_into().map_err(|_| VaultError::InvalidKey)?;
                Ok(Self::from_key(key))
            }
            Err(keyring::Error::NoEntry) => {
                let key = generate_key()?;
                let encoded = STANDARD.encode(key);
                if entry.set_password(&encoded).is_err() {
                    return Self::open_file_backend(data_dir);
                }
                Ok(Self::from_key(key))
            }
            Err(_) => Self::open_file_backend(data_dir),
        }
    }

    /// Open (or create) the raw 32-byte key at `<data_dir>/secrets.key`.
    pub fn open_file_backend(data_dir: &Path) -> Result<Self, VaultError> {
        fs::create_dir_all(data_dir)?;
        let key_path: PathBuf = data_dir.join(KEY_FILE_NAME);

        match fs::read(&key_path) {
            Ok(bytes) => {
                let key: [u8; KEY_LEN] = bytes.try_into().map_err(|_| VaultError::InvalidKey)?;
                Ok(Self::from_key(key))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let key = generate_key()?;
                match create_key_file(&key_path, &key) {
                    Ok(()) => Ok(Self::from_key(key)),
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                        let bytes = fs::read(&key_path)?;
                        let key: [u8; KEY_LEN] =
                            bytes.try_into().map_err(|_| VaultError::InvalidKey)?;
                        Ok(Self::from_key(key))
                    }
                    Err(err) => Err(err.into()),
                }
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Encrypt `plain` and return `base64(nonce || ciphertext || tag)`.
    pub fn encrypt(&self, plain: &str) -> Result<String, VaultError> {
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let mut nonce_bytes = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce_bytes).map_err(|_| VaultError::Crypto)?;
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plain.as_bytes())
            .map_err(|_| VaultError::Crypto)?;

        let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ciphertext);
        Ok(STANDARD.encode(out))
    }

    /// Decrypt a value produced by [`SecretVault::encrypt`].
    pub fn decrypt(&self, encoded: &str) -> Result<String, VaultError> {
        let raw = STANDARD
            .decode(encoded.trim())
            .map_err(|_| VaultError::InvalidFormat)?;
        if raw.len() < NONCE_LEN + TAG_LEN {
            return Err(VaultError::InvalidFormat);
        }
        let (nonce_bytes, ciphertext) = raw.split_at(NONCE_LEN);
        let cipher = ChaCha20Poly1305::new((&self.key).into());
        let nonce = Nonce::from_slice(nonce_bytes);
        let plain = cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| VaultError::Crypto)?;
        String::from_utf8(plain).map_err(|_| VaultError::InvalidFormat)
    }
}

fn generate_key() -> Result<[u8; KEY_LEN], VaultError> {
    let mut key = [0u8; KEY_LEN];
    getrandom::fill(&mut key).map_err(|_| VaultError::Crypto)?;
    Ok(key)
}

fn create_key_file(path: &Path, key: &[u8; KEY_LEN]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(key)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_decrypt_roundtrip_and_tamper_detection() {
        let vault = SecretVault::from_key([7u8; 32]);
        let enc = vault.encrypt("refresh-token-abc").unwrap();
        assert_ne!(enc, "refresh-token-abc");
        assert!(!enc.contains("refresh"));
        assert_eq!(vault.decrypt(&enc).unwrap(), "refresh-token-abc");
        let other = SecretVault::from_key([8u8; 32]);
        assert!(other.decrypt(&enc).is_err());

        let mut raw = base64::engine::general_purpose::STANDARD
            .decode(&enc)
            .unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        let tampered = base64::engine::general_purpose::STANDARD.encode(raw);
        assert!(vault.decrypt(&tampered).is_err());
        assert!(vault.decrypt("not-base64!!").is_err());
        assert!(vault.decrypt("AAAA").is_err());
    }

    #[test]
    fn file_key_is_reused_and_restricted_to_owner() {
        let dir = tempfile::tempdir().unwrap();
        let vault = SecretVault::open_file_backend(dir.path()).unwrap();
        let enc = vault.encrypt("hello").unwrap();
        let reopened = SecretVault::open_file_backend(dir.path()).unwrap();
        assert_eq!(reopened.decrypt(&enc).unwrap(), "hello");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secrets.key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn bad_key_file_length_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("secrets.key"), b"short").unwrap();
        assert!(matches!(
            SecretVault::open_file_backend(dir.path()),
            Err(VaultError::InvalidKey)
        ));
    }
}
