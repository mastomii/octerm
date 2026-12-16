//! Secrets at rest: passwords, passphrases, private keys and the sync token never sit in the
//! JSON files in clear text.
//!
//! * Windows: DPAPI (`CryptProtectData`). Only the same Windows user on the same machine can
//!   open them.
//! * macOS and Linux: AES-256-GCM with a random device key. The key is kept in the system
//!   keychain (the login Keychain on macOS, the Secret Service on Linux: GNOME Keyring or
//!   KWallet). Where there is no keychain, as on a server without a desktop session, the key
//!   is kept in `vault.key` in the data folder, readable only by its owner, the way ssh keeps
//!   its own keys.

use base64::Engine;
use std::path::Path;

use crate::sync::crypto::{self, Key};

/// Sealed with DPAPI (Windows).
const PREFIX: &str = "dpapi:";
/// Sealed with the device key (macOS, Linux).
const DEVICE: &str = "kc:";
const AAD: &str = "octerm-vault";

/// Seal a secret for storage. Empty stays empty.
pub fn seal(plain: &str) -> String {
    if plain.is_empty() || plain.starts_with(PREFIX) || plain.starts_with(DEVICE) {
        return plain.to_string();
    }
    #[cfg(windows)]
    {
        match protect(plain.as_bytes()) {
            Some(bytes) => format!("{}{}", PREFIX, base64::engine::general_purpose::STANDARD.encode(bytes)),
            None => plain.to_string(),
        }
    }
    #[cfg(not(windows))]
    {
        match device_keys() {
            Some(k) => seal_with(k, plain),
            None => plain.to_string(),
        }
    }
}

/// Open a stored secret. Values written before sealing existed come back unchanged.
pub fn open(stored: &str) -> String {
    match try_open(stored) {
        Some(s) => s,
        // A device-sealed value this device cannot open (its key is gone, or the keychain
        // refused) stays sealed rather than turning into an empty string that the next save
        // would write over it. DPAPI values keep their old behaviour.
        None if stored.starts_with(DEVICE) => stored.to_string(),
        None => String::new(),
    }
}

/// Open a stored secret, or None when it is sealed and this account cannot open it.
pub fn try_open(stored: &str) -> Option<String> {
    if let Some(sealed) = stored.strip_prefix(DEVICE) {
        return device_keys().and_then(|k| open_with(k, sealed));
    }
    let Some(b64) = stored.strip_prefix(PREFIX) else {
        return Some(stored.to_string());
    };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    unprotect(&bytes).and_then(|b| String::from_utf8(b).ok())
}

/// How secrets are kept on this system, for the Settings page.
pub fn protection() -> &'static str {
    if cfg!(windows) {
        "Passwords, passphrases and private keys are encrypted with Windows DPAPI: only your Windows account on this computer can read them."
    } else if cfg!(target_os = "macos") {
        "Passwords, passphrases and private keys are encrypted with a key kept in your login Keychain: only your macOS account on this Mac can read them."
    } else {
        "Passwords, passphrases and private keys are encrypted with a key kept in the system keyring (GNOME Keyring or KWallet), or in vault.key in the data folder when there is none."
    }
}

/// Short name of the system protection, as in "sealed with DPAPI".
pub fn protection_name() -> &'static str {
    if cfg!(windows) {
        "DPAPI"
    } else if cfg!(target_os = "macos") {
        "the Keychain"
    } else {
        "the system keyring"
    }
}

/// The device keys: the one new values are sealed with, then any older one still worth trying
/// (a `vault.key` made while the keychain was out of reach).
#[cfg_attr(windows, allow(dead_code))]
struct DeviceKeys {
    primary: Key,
    others: Vec<Key>,
}

#[cfg_attr(windows, allow(dead_code))]
fn seal_with(k: &DeviceKeys, plain: &str) -> String {
    format!("{}{}", DEVICE, crypto::seal(&k.primary, AAD, plain.as_bytes()))
}

fn open_with(k: &DeviceKeys, sealed: &str) -> Option<String> {
    std::iter::once(&k.primary)
        .chain(k.others.iter())
        .find_map(|key| crypto::open(key, AAD, sealed).ok())
        .and_then(|b| String::from_utf8(b).ok())
}

#[cfg(windows)]
fn device_keys() -> Option<&'static DeviceKeys> {
    None
}

#[cfg(not(windows))]
fn device_keys() -> Option<&'static DeviceKeys> {
    static KEYS: std::sync::OnceLock<Option<DeviceKeys>> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| {
        // OCTERM_HOME (tests, side-by-side copies) keeps everything in that folder.
        let chain = if std::env::var_os("OCTERM_HOME").is_some() { None } else { keychain::key() };
        load_keys(&crate::store::data_dir(), chain)
    })
    .as_ref()
}

/// Pick the device keys from the keychain's key (if the keychain answered) and `vault.key` in
/// `dir`. A `vault.key` is made only when there is no keychain key and no file yet.
#[cfg_attr(windows, allow(dead_code))]
fn load_keys(dir: &Path, chain: Option<Key>) -> Option<DeviceKeys> {
    let file = dir.join("vault.key");
    let from_file = std::fs::read_to_string(&file).ok().and_then(|s| crypto::unb64(s.trim()).ok()).and_then(|b| crypto::key_from(&b).ok());
    match (chain, from_file) {
        (Some(k), f) => Some(DeviceKeys { primary: k, others: f.into_iter().collect() }),
        (None, Some(f)) => Some(DeviceKeys { primary: f, others: Vec::new() }),
        (None, None) => {
            let k = crypto::new_key();
            write_private(&file, crypto::b64(&k).as_bytes()).ok()?;
            Some(DeviceKeys { primary: k, others: Vec::new() })
        }
    }
}

/// Write a file only its owner can read (0600 on Unix).
#[cfg_attr(windows, allow(dead_code))]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

/// The device key in the system keychain, made on first use.
#[cfg(not(windows))]
mod keychain {
    use crate::sync::crypto::{self, Key};
    use keyring_core::{CredentialStore, Entry, Error};
    use std::sync::Arc;

    const SERVICE: &str = "Octerm";
    const ACCOUNT: &str = "device-key";

    fn store() -> Option<Arc<CredentialStore>> {
        #[cfg(target_os = "macos")]
        let s: Arc<CredentialStore> = apple_native_keyring_store::keychain::Store::new().ok()?;
        #[cfg(not(target_os = "macos"))]
        let s: Arc<CredentialStore> = zbus_secret_service_keyring_store::Store::new().ok()?;
        Some(s)
    }

    /// The key, or None when there is no keychain or it refused (locked, or the user said no).
    pub fn key() -> Option<Key> {
        let entry = Entry::new_in_store(&store()?, SERVICE, ACCOUNT).ok()?;
        match entry.get_secret() {
            Ok(b) => crypto::key_from(&b).ok(),
            Err(Error::NoEntry) => {
                let k = crypto::new_key();
                entry.set_secret(&k).ok()?;
                // Use it only once the keychain gives the same key back.
                match entry.get_secret() {
                    Ok(b) if b == k => Some(k),
                    _ => None,
                }
            }
            Err(e) => {
                eprintln!("octerm: the keychain did not answer ({e}); using vault.key");
                None
            }
        }
    }
}

#[cfg(windows)]
fn protect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: the input blob points at `data` for the duration of the call; the output buffer
    // is allocated by the system, copied, then released with LocalFree.
    unsafe {
        let ok = CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out);
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(v)
    }
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: as in `protect`.
    unsafe {
        let ok = CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out);
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(v)
    }
}

#[cfg(not(windows))]
fn unprotect(_data: &[u8]) -> Option<Vec<u8>> {
    // DPAPI values come only from Windows; another system cannot open them.
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn round_trip() {
        let s = super::seal("hunter2");
        assert_eq!(super::open(&s), "hunter2");
        assert_eq!(super::open("plain"), "plain");
        assert_eq!(super::seal(""), "");
    }

    /// The macOS and Linux path, run on every platform with a key file instead of a keychain.
    #[test]
    fn device_keys() {
        use super::*;
        let dir = std::env::temp_dir().join(format!("octerm-vault-{}", crypto::token()));
        std::fs::create_dir_all(&dir).unwrap();
        // No keychain: a vault.key is made, and the same one is read back next time.
        let a = load_keys(&dir, None).unwrap();
        let sealed = seal_with(&a, "s3cret");
        assert!(sealed.starts_with(DEVICE) && !sealed.contains("s3cret"));
        let b = load_keys(&dir, None).unwrap();
        assert_eq!(open_with(&b, &sealed[DEVICE.len()..]).as_deref(), Some("s3cret"));
        // The keychain shows up later: its key seals, the old file key still opens.
        let chain = crypto::new_key();
        let c = load_keys(&dir, Some(chain)).unwrap();
        assert_eq!(c.primary, chain);
        assert_eq!(open_with(&c, &sealed[DEVICE.len()..]).as_deref(), Some("s3cret"));
        // With the keychain answering from the start, no file is made.
        let dir2 = dir.join("fresh");
        std::fs::create_dir_all(&dir2).unwrap();
        load_keys(&dir2, Some(chain)).unwrap();
        assert!(!dir2.join("vault.key").exists());
        // A wrong key cannot open it.
        let wrong = DeviceKeys { primary: crypto::new_key(), others: Vec::new() };
        assert_eq!(open_with(&wrong, &sealed[DEVICE.len()..]), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
