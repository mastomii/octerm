//! App lock: an optional password that encrypts what Octerm keeps on disk.
//!
//! With a password set, `octerm.json`, `sync.json` and every session transcript are sealed with
//! a random data key (ChaCha20-Poly1305). The data key is kept in `lock.json`, sealed with a key
//! derived from the password (PBKDF2-HMAC-SHA256, 600 000 rounds) and then with DPAPI, so the
//! files need both the password and this Windows account to open. Changing the password only
//! re-seals the data key. Nothing here is post-quantum-weak: it is all symmetric.
//!
//! The data key lives in memory only while the app is unlocked. Files without the `MAGIC`
//! prefix are read as plain text, so turning the lock on or off never leaves a file unreadable
//! half-way.

use crate::sync::crypto::{self, Key};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAGIC: &str = "octerm-locked:v1:";
const LOG_MAGIC: &[u8] = b"octerm-locked-log:v1\n";
pub const ITERATIONS: u32 = 600_000;
pub const MIN_LEN: usize = 8;

#[derive(Serialize, Deserialize)]
struct Header {
    v: u32,
    kdf: String,
    iter: u32,
    salt: String,
    /// The data key, sealed with the password key, then with DPAPI.
    key: String,
}

static KEY: Mutex<Option<Key>> = Mutex::new(None);

fn key() -> Option<Key> {
    *KEY.lock().unwrap_or_else(|e| e.into_inner())
}

fn set_key(k: Option<Key>) {
    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = k;
}

pub fn path() -> PathBuf {
    crate::store::data_dir().join("lock.json")
}

/// A password is set.
pub fn enabled() -> bool {
    path().exists()
}

fn password_key(password: &str, salt: &[u8], iter: u32) -> Key {
    let mut out = [0u8; 32];
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, NonZeroU32::new(iter.max(1)).unwrap(), salt, password.as_bytes(), &mut out);
    out
}

fn read_header() -> Result<Header, String> {
    let text = fs::read_to_string(path()).map_err(|e| format!("Could not read the lock file: {}", e))?;
    serde_json::from_str(&text).map_err(|_| "The lock file is damaged.".to_string())
}

fn write_header(h: &Header) -> Result<(), String> {
    write_atomic(&path(), serde_json::to_string_pretty(h).map_err(|e| e.to_string())?.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn wrap(h_iter: u32, password: &str, data_key: &Key) -> Header {
    let salt = crypto::random::<16>();
    let pk = password_key(password, &salt, h_iter);
    Header { v: 1, kdf: "pbkdf2-sha256".into(), iter: h_iter, salt: crypto::b64(&salt), key: crate::vault::seal(&crypto::seal(&pk, "lock-key", data_key)) }
}

/// The data key behind `password`, without unlocking. Slow on purpose (PBKDF2).
fn data_key(password: &str) -> Result<Key, String> {
    let h = read_header()?;
    let salt = crypto::unb64(&h.salt)?;
    let pk = password_key(password, &salt, h.iter);
    let sealed = crate::vault::try_open(&h.key).unwrap_or_default();
    if sealed.is_empty() {
        return Err("The lock file cannot be opened by this user account on this computer.".into());
    }
    let k = crypto::open(&pk, "lock-key", &sealed).map_err(|_| "Wrong password.".to_string())?;
    crypto::key_from(&k)
}

/// Check `password` and keep the data key in memory.
pub fn unlock(password: &str) -> Result<(), String> {
    let k = data_key(password)?;
    set_key(Some(k));
    Ok(())
}

/// True when `password` is the app password.
pub fn check(password: &str) -> bool {
    data_key(password).map(|k| Some(k) == key()).unwrap_or(false)
}

pub fn password_problem(pw: &str, again: &str) -> Option<&'static str> {
    if pw.chars().count() < MIN_LEN {
        Some("Use at least 8 characters.")
    } else if pw != again {
        Some("The two passwords differ.")
    } else {
        None
    }
}

fn aad(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Read a data file: sealed files are opened with the data key, plain ones returned as they are.
/// `Ok(None)` when the file does not exist.
pub fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    match bytes.strip_prefix(MAGIC.as_bytes()) {
        Some(rest) => {
            let k = key().ok_or_else(|| "Octerm is locked.".to_string())?;
            crypto::open(&k, &aad(path), &String::from_utf8_lossy(rest)).map(Some).map_err(|_| format!("{} could not be decrypted.", aad(path)))
        }
        None => Ok(Some(bytes)),
    }
}

/// Sealed files are here but `lock.json` is not (deleted, or not copied along). Nothing may be
/// written then: an empty database saved over the sealed one would lose it for good.
pub fn orphaned() -> bool {
    if enabled() {
        return false;
    }
    let sealed = |p: &Path| fs::read(p).map(|b| b.starts_with(MAGIC.as_bytes()) || b.starts_with(LOG_MAGIC)).unwrap_or(false);
    data_files().iter().any(|p| sealed(p)) || transcripts(&[]).iter().any(|p| sealed(p))
}

/// Write a data file atomically, sealed when the lock is on.
pub fn write(path: &Path, plain: &[u8]) -> Result<(), String> {
    if !enabled() && fs::read(path).map(|b| b.starts_with(MAGIC.as_bytes())).unwrap_or(false) {
        return Err(format!("{} is encrypted but lock.json is missing; nothing was saved.", aad(path)));
    }
    if enabled() {
        let k = key().ok_or_else(|| "Octerm is locked; nothing was saved.".to_string())?;
        let sealed = format!("{}{}", MAGIC, crypto::seal(&k, &aad(path), plain));
        write_atomic(path, sealed.as_bytes())
    } else {
        write_atomic(path, plain)
    }
}

/// A session transcript being written. Sealed transcripts are one sealed chunk per line.
pub struct LogWriter {
    file: fs::File,
    key: Option<Key>,
}

impl LogWriter {
    pub fn create(path: &Path) -> Option<LogWriter> {
        let key = if enabled() { Some(key()?) } else { None };
        let new = !path.exists();
        let mut file = fs::OpenOptions::new().create(true).append(true).open(path).ok()?;
        if key.is_some() && new {
            file.write_all(LOG_MAGIC).ok()?;
        }
        Some(LogWriter { file, key })
    }

    pub fn write(&mut self, data: &[u8]) {
        let _ = match &self.key {
            Some(k) => self.file.write_all(format!("{}\n", crypto::seal(k, "log", data)).as_bytes()),
            None => self.file.write_all(data),
        };
    }
}

/// Seal a finished plain transcript when the lock is on and open. Done quietly: a transcript
/// that cannot be sealed stays as it was.
pub fn seal_log(path: &Path) {
    let Some(k) = key().filter(|_| enabled()) else { return };
    let Ok(raw) = fs::read(path) else { return };
    if raw.starts_with(LOG_MAGIC) {
        return;
    }
    let mut out = LOG_MAGIC.to_vec();
    if !raw.is_empty() {
        out.extend_from_slice(format!("{}\n", crypto::seal(&k, "log", &raw)).as_bytes());
    }
    let _ = write_atomic(path, &out);
}

/// Seal every plain transcript except those still being written (by id).
pub fn seal_logs(open_logs: &[String]) {
    for p in transcripts(open_logs) {
        seal_log(&p);
    }
}

/// A transcript's bytes, sealed or plain.
pub fn read_log(path: &Path) -> Vec<u8> {
    let raw = fs::read(path).unwrap_or_default();
    let Some(rest) = raw.strip_prefix(LOG_MAGIC) else { return raw };
    let Some(k) = key() else { return Vec::new() };
    let mut out = Vec::new();
    for line in String::from_utf8_lossy(rest).lines() {
        if let Ok(chunk) = crypto::open(&k, "log", line) {
            out.extend_from_slice(&chunk);
        }
    }
    out
}

/// The data files the lock covers, besides transcripts.
fn data_files() -> Vec<PathBuf> {
    vec![crate::store::db_path(), crate::store::rollback_path(), crate::sync::state_path()]
}

fn transcripts(skip: &[String]) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(crate::store::logs_dir()) else { return Vec::new() };
    rd.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == "log").unwrap_or(false))
        .filter(|p| !skip.iter().any(|id| p.file_stem().map(|s| s.to_string_lossy() == id.as_str()).unwrap_or(false)))
        .collect()
}

/// Turn the lock on with `password`. Transcripts still being written (`open_logs`, by id)
/// stay plain. The lock file is written first: until each file is rewritten it reads as plain.
pub fn enable(password: &str, open_logs: &[String]) -> Result<(), String> {
    enable_with(password, open_logs, ITERATIONS)
}

fn enable_with(password: &str, open_logs: &[String], iter: u32) -> Result<(), String> {
    if enabled() {
        return Err("A password is already set.".into());
    }
    let dk = crypto::new_key();
    let plain: Vec<(PathBuf, Vec<u8>)> = data_files().into_iter().filter_map(|p| read(&p).ok().flatten().map(|b| (p, b))).collect();
    write_header(&wrap(iter, password, &dk))?;
    set_key(Some(dk));
    for (p, b) in plain {
        write(&p, &b)?;
    }
    seal_logs(open_logs);
    Ok(())
}

/// Change the password. The data stays as it is; only the data key is sealed again.
pub fn change(old: &str, new: &str) -> Result<(), String> {
    let dk = data_key(old)?;
    let iter = read_header().map(|h| h.iter).unwrap_or(ITERATIONS);
    write_header(&wrap(iter, new, &dk))?;
    set_key(Some(dk));
    Ok(())
}

/// Turn the lock off: every file is written plain again, then the lock file goes.
pub fn disable(password: &str) -> Result<(), String> {
    let dk = data_key(password)?;
    set_key(Some(dk));
    for p in data_files() {
        if let Some(b) = read(&p)? {
            write_atomic(&p, &b)?;
        }
    }
    for p in transcripts(&[]) {
        let raw = fs::read(&p).unwrap_or_default();
        if raw.starts_with(LOG_MAGIC) {
            let _ = write_atomic(&p, &read_log(&p));
        }
    }
    fs::remove_file(path()).map_err(|e| e.to_string())?;
    set_key(None);
    Ok(())
}

/// Forgotten password: move the locked data aside (into `locked-<time>`) and start empty. The
/// moved files open again if the password comes back to mind (put them back, with `lock.json`).
pub fn set_aside() -> Result<PathBuf, String> {
    let dir = crate::store::data_dir().join(format!("locked-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for p in data_files().into_iter().chain([path(), crate::store::logs_dir()]) {
        if p.exists() {
            if let Some(name) = p.file_name() {
                fs::rename(&p, dir.join(name)).map_err(|e| e.to_string())?;
            }
        }
    }
    set_key(None);
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test: the data folder and the key are process-wide.
    #[test]
    fn lock_round_trip() {
        let dir = std::env::temp_dir().join(format!("octerm-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        std::env::set_var("OCTERM_HOME", &dir);

        let db = crate::store::db_path();
        write(&db, b"{\"hosts\":[]}").unwrap();
        let logs = crate::store::logs_dir();
        fs::write(logs.join("old.log"), b"plain transcript").unwrap();
        fs::write(logs.join("live.log"), b"still open").unwrap();

        assert!(password_problem("short", "short").is_some());
        assert!(password_problem("long enough", "long enougH").is_some());
        enable_with("correct horse", &["live".into()], 1000).unwrap();
        assert!(enabled() && key().is_some());
        let on_disk = fs::read_to_string(&db).unwrap();
        assert!(on_disk.starts_with(MAGIC) && !on_disk.contains("hosts"), "the database is sealed");
        assert_eq!(read(&db).unwrap().unwrap(), b"{\"hosts\":[]}");
        assert!(fs::read(logs.join("old.log")).unwrap().starts_with(LOG_MAGIC));
        assert_eq!(read_log(&logs.join("old.log")), b"plain transcript");
        assert_eq!(fs::read(logs.join("live.log")).unwrap(), b"still open", "an open transcript is left alone");
        seal_log(&logs.join("live.log"));
        assert_eq!(read_log(&logs.join("live.log")), b"still open", "and sealed once it is closed");
        assert!(!String::from_utf8_lossy(&fs::read(logs.join("live.log")).unwrap()).contains("still open"));

        let mut lw = LogWriter::create(&logs.join("new.log")).unwrap();
        lw.write(b"hello ");
        lw.write(b"world");
        drop(lw);
        assert!(!String::from_utf8_lossy(&fs::read(logs.join("new.log")).unwrap()).contains("hello"));
        assert_eq!(read_log(&logs.join("new.log")), b"hello world");

        // Locked: nothing opens, nothing is written.
        set_key(None);
        assert!(key().is_none());
        assert!(read(&db).is_err());
        assert!(write(&db, b"{}").is_err());
        assert_eq!(unlock("wrong password").unwrap_err(), "Wrong password.");
        unlock("correct horse").unwrap();
        assert!(check("correct horse") && !check("nope nope"));

        change("correct horse", "battery staple").unwrap();
        set_key(None);
        assert!(unlock("correct horse").is_err());
        unlock("battery staple").unwrap();

        disable("battery staple").unwrap();
        assert!(!enabled());
        assert_eq!(fs::read(&db).unwrap(), b"{\"hosts\":[]}");
        assert_eq!(fs::read(logs.join("new.log")).unwrap(), b"hello world");

        // lock.json gone: the sealed files are kept, never overwritten.
        enable_with("third time", &[], 1000).unwrap();
        let lock_file = fs::read(path()).unwrap();
        fs::remove_file(path()).unwrap();
        set_key(None);
        assert!(orphaned());
        assert!(write(&db, b"{}").is_err(), "an empty database must not replace the sealed one");
        assert!(fs::read(&db).unwrap().starts_with(MAGIC.as_bytes()));
        fs::write(path(), lock_file).unwrap();
        assert!(!orphaned());
        unlock("third time").unwrap();
        disable("third time").unwrap();

        let rollback = crate::store::rollback_path();
        let mut current = crate::model::Db::default();
        current.hosts.push(crate::model::Host::blank(22));
        let replacement = crate::model::Db::default();
        crate::store::save(&current).unwrap();
        fs::create_dir(rollback.with_extension("tmp")).unwrap();
        assert!(crate::store::restore(&current, &replacement).is_err());
        assert_eq!(crate::store::load().unwrap().hosts.len(), 1);
        fs::remove_dir(rollback.with_extension("tmp")).unwrap();
        enable_with("again and again", &[], 1000).unwrap();
        crate::store::restore(&current, &replacement).unwrap();
        assert!(crate::store::load().unwrap().hosts.is_empty());
        assert!(fs::read(&rollback).unwrap().starts_with(MAGIC.as_bytes()));
        assert_eq!(crate::store::read_backup(&rollback).unwrap().hosts.len(), 1);
        let aside = set_aside().unwrap();
        assert!(aside.join(rollback.file_name().unwrap()).exists());
        assert!(!enabled() && !db.exists() && aside.join("lock.json").exists());
        std::env::remove_var("OCTERM_HOME");
        let _ = fs::remove_dir_all(&dir);
    }
}
