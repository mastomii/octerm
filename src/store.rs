//! Local storage: one JSON file in the user's app-data folder (`%APPDATA%\Octerm` on Windows,
//! `~/Library/Application Support/Octerm` on macOS, `~/.local/share/octerm` on Linux)
//! plus one transcript file per logged session. Optional cloud sync lives apart (`sync/`). Writes are
//! atomic (temp file, then rename) and secrets are sealed by `vault`.

use crate::model::Db;
use crate::vault;
use std::fs;
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("OCTERM_HOME") {
        let p = PathBuf::from(h);
        let _ = fs::create_dir_all(&p);
        return p;
    }
    // Portable mode: a `data` folder next to the program (as in the portable zip).
    if let Some(p) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("data"))).filter(|p| p.is_dir()) {
        return p;
    }
    let dir = app_dir();
    let _ = fs::create_dir_all(&dir);
    #[cfg(unix)]
    {
        // Only the owner may look inside, as with ~/.ssh.
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    dir
}

/// The per-user data folder, by each system's convention.
fn app_dir() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = env("HOME").unwrap_or_else(|| PathBuf::from("."));
    if cfg!(windows) {
        env("APPDATA").unwrap_or(home).join("Octerm")
    } else if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support").join("Octerm")
    } else {
        env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local").join("share")).join("octerm")
    }
}

pub fn db_path() -> PathBuf {
    data_dir().join("octerm.json")
}

pub fn rollback_path() -> PathBuf {
    data_dir().join("octerm-before-restore.json")
}

pub fn logs_dir() -> PathBuf {
    let d = data_dir().join("logs");
    let _ = fs::create_dir_all(&d);
    d
}

pub fn log_path(id: &str) -> PathBuf {
    logs_dir().join(format!("{}.log", id))
}

/// Load the database. With the app lock on, call it only once unlocked.
pub fn load() -> Result<Db, String> {
    load_from(&db_path(), &crate::sync::state_path())
}

fn load_from(path: &std::path::Path, sync: &std::path::Path) -> Result<Db, String> {
    let Some(bytes) = crate::lock::read(path)? else {
        // An empty database paired with a previous sync snapshot would delete remote items.
        if sync.try_exists().map_err(|e| e.to_string())? {
            return Err("octerm.json is missing but sync settings are present.".into());
        }
        return Ok(Db::default());
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if !value["hosts"].is_array() {
        return Err("The server list is missing or invalid.".into());
    }
    let mut db: Db = serde_json::from_value(value).map_err(|e| e.to_string())?;
    open_secrets(&mut db);
    db.version = 1;
    Ok(db)
}

#[test]
fn load_distinguishes_first_run_from_data_loss() {
    let dir = std::env::temp_dir().join(crate::model::new_id("octerm-load"));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("octerm.json");
    let sync = dir.join("sync.json");
    assert!(load_from(&path, &sync).unwrap().hosts.is_empty());
    fs::write(&sync, "{}").unwrap();
    assert!(load_from(&path, &sync).is_err());
    for corrupt in ["{", "{}", r#"{"hosts":null}"#] {
        fs::write(&path, corrupt).unwrap();
        assert!(load_from(&path, &sync).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), corrupt);
    }
    fs::write(&path, r#"{"hosts":[]}"#).unwrap();
    assert!(load_from(&path, &sync).unwrap().hosts.is_empty());
    assert!(load_from(&dir, &sync).is_err());
    fs::remove_dir_all(dir).unwrap();
}

pub fn save(db: &Db) -> Result<(), String> {
    save_to(db, &db_path())
}

fn save_to(db: &Db, path: &std::path::Path) -> Result<(), String> {
    let mut sealed = db.clone();
    seal_secrets(&mut sealed);
    let text = serde_json::to_string_pretty(&sealed).map_err(|e| e.to_string())?;
    // Sealed with the app password when it is on.
    crate::lock::write(path, text.as_bytes())
}

/// Keep unsaved edits too. Neither write uses the plain-text export format.
pub fn restore(current: &Db, replacement: &Db) -> Result<(), String> {
    save_to(current, &rollback_path()).map_err(|e| format!("Could not save the previous data: {e}"))?;
    save(replacement).map_err(|e| format!("Could not restore the backup: {e}"))
}

fn seal_secrets(db: &mut Db) {
    for h in db.hosts.iter_mut() {
        h.password = vault::seal(&h.password);
    }
    for g in db.groups.iter_mut() {
        g.password = vault::seal(&g.password);
    }
    for k in db.keys.iter_mut() {
        k.private = vault::seal(&k.private);
        k.passphrase = vault::seal(&k.passphrase);
    }
}

fn open_secrets(db: &mut Db) {
    for h in db.hosts.iter_mut() {
        h.password = vault::open(&h.password);
    }
    for g in db.groups.iter_mut() {
        g.password = vault::open(&g.password);
    }
    for k in db.keys.iter_mut() {
        k.private = vault::open(&k.private);
        k.passphrase = vault::open(&k.passphrase);
    }
}

/// Write a JSON backup (secrets included, in clear text) to `path`.
pub fn export_backup(db: &Db, path: &std::path::Path, include_secrets: bool) -> Result<(), String> {
    let mut copy = db.clone();
    copy.logs.clear();
    if !include_secrets {
        for h in copy.hosts.iter_mut() {
            h.password.clear();
        }
        for g in copy.groups.iter_mut() {
            g.password.clear();
        }
        for k in copy.keys.iter_mut() {
            k.private.clear();
            k.passphrase.clear();
        }
    }
    let text = serde_json::to_string_pretty(&copy).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

/// Read a JSON export or the protected local copy from the previous restore.
pub fn read_backup(path: &std::path::Path) -> Result<Db, String> {
    let bytes = crate::lock::read(path)?.ok_or("The backup file is missing.")?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("Not an Octerm backup: {e}"))?;
    // Db supplies defaults for old installations, so deserializing alone even accepts {}.
    if !matches!(value["version"].as_u64(), Some(1 | 2)) || !value["hosts"].is_array() || !value["keys"].is_array() || !value["settings"].is_object() {
        return Err("Not a supported Octerm backup.".into());
    }
    let mut db: Db = serde_json::from_value(value).map_err(|e| format!("Not an Octerm backup: {e}"))?;
    open_secrets(&mut db);
    Ok(db)
}

#[test]
fn backup_requires_an_octerm_export() {
    let path = std::env::temp_dir().join(crate::model::new_id("octerm-backup"));
    for invalid in ["{}", r#"{"hosts":[]}"#, r#"{"version":1,"other":[]}"#, r#"{"version":3,"hosts":[],"keys":[],"settings":{}}"#] {
        fs::write(&path, invalid).unwrap();
        assert!(read_backup(&path).is_err());
    }
    let mut db = Db::default();
    export_backup(&db, &path, false).unwrap();
    assert!(read_backup(&path).unwrap().hosts.is_empty());
    db.version = 1;
    db.hosts.push(crate::model::Host::blank(22));
    export_backup(&db, &path, true).unwrap();
    assert_eq!(read_backup(&path).unwrap().hosts.len(), 1);
    fs::remove_file(path).unwrap();
}
