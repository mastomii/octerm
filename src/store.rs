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

pub fn logs_dir() -> PathBuf {
    let d = data_dir().join("logs");
    let _ = fs::create_dir_all(&d);
    d
}

pub fn log_path(id: &str) -> PathBuf {
    logs_dir().join(format!("{}.log", id))
}

/// Load the database. With the app lock on, call it only once unlocked.
pub fn load() -> Db {
    let path = db_path();
    let text = match crate::lock::read(&path) {
        Ok(b) => b.map(|b| String::from_utf8_lossy(&b).to_string()),
        Err(e) => {
            // Locked or undecryptable: start empty; `save` refuses to write over it.
            eprintln!("octerm: {}", e);
            None
        }
    };
    let mut db: Db = match text {
        Some(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            // Keep the unreadable file aside instead of overwriting it.
            let _ = fs::copy(&path, path.with_extension("json.broken"));
            eprintln!("octerm: could not read {}: {}", path.display(), e);
            Db::default()
        }),
        None => Db::default(),
    };
    open_secrets(&mut db);
    db.version = 1;
    db
}

pub fn save(db: &Db) -> Result<(), String> {
    let mut sealed = db.clone();
    seal_secrets(&mut sealed);
    let text = serde_json::to_string_pretty(&sealed).map_err(|e| e.to_string())?;
    // Sealed with the app password when it is on.
    crate::lock::write(&db_path(), text.as_bytes())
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

/// Read a backup written by `export_backup`.
pub fn read_backup(path: &std::path::Path) -> Result<Db, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut db: Db = serde_json::from_str(&text).map_err(|e| format!("not an Octerm backup: {}", e))?;
    open_secrets(&mut db);
    Ok(db)
}
