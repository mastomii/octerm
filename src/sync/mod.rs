//! Optional cloud sync through the user's own Cloudflare Worker + D1.
//!
//! Every server, group, key, known host, snippet, port forward and access-log row is one row on the server,
//! sealed on this device with the vault key (see `crypto`). A cycle pulls rows newer than the
//! last seen revision, applies the ones this device has not changed since, then pushes what did
//! change here (a change is spotted by comparing each item's hash with the hash recorded at the
//! last sync). An item changed on both sides keeps this device's version: the last writer wins.
//!
//! Sync settings live in their own file (`sync.json`), outside the data that is synced; the
//! device token and the vault key in it are sealed by `vault` like every other secret.

pub mod api;
pub mod cloudflare;
pub mod crypto;
pub mod pair;
pub mod rotation;
#[cfg(test)]
mod tests;

use crate::model::{Access, Db, Group, Host, KnownHost, PortForward, Snippet, SshKey};
use crate::vault;
use api::{ApiError, Worker};
use crypto::Key;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

pub const WORKER_NAME: &str = "octerm-sync";
pub const DB_NAME: &str = "octerm-sync";
pub const WORKER_JS: &str = include_str!("../../cloud/worker.js");

/// What `sync.json` keeps.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SyncState {
    pub url: String,
    pub device_id: String,
    pub device_name: String,
    /// Sealed device token.
    pub token: String,
    /// Sealed vault key (base64).
    pub key: String,
    #[serde(default)]
    pub epoch: i64,
    #[serde(default)]
    pub recipient_seed: String,
    #[serde(default)]
    pub cursor: i64,
    /// `kind/id` → hash of the item as last synced.
    #[serde(default)]
    pub hashes: BTreeMap<String, String>,
    #[serde(default)]
    pub last_ok: i64,
    #[serde(default)]
    pub account: String,
    /// When the device token was issued (ms); it is replaced after `TOKEN_DAYS`.
    #[serde(default)]
    pub token_at: i64,
}

/// How long a device keeps one token before it asks for a new one.
pub const TOKEN_DAYS: i64 = 30;

impl SyncState {
    /// Before the first connection can change recency, translate matching old snapshots.
    /// A mismatched snapshot may represent a real unsynced edit and must stay untouched.
    pub fn migrate_host_hashes(&mut self, db: &Db) -> bool {
        let mut changed = false;
        for h in db.hosts.iter().filter(|h| h.last_connected != 0) {
            if let Some(saved) = self.hashes.get_mut(&format!("host/{}", h.id)) {
                if *saved == item("host", &h.id, h).hash {
                    *saved = host_item(h.clone()).hash;
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn new(url: &str, device_id: &str, device_name: &str, token: &str, key: &Key) -> SyncState {
        SyncState {
            url: api::normalize_url(url),
            device_id: device_id.into(),
            device_name: device_name.into(),
            token: vault::seal(token),
            key: vault::seal(&crypto::b64(key)),
            token_at: crate::model::now_ms(),
            ..Default::default()
        }
    }

    /// True when the token is old enough to be replaced.
    pub fn token_due(&self, now_ms: i64) -> bool {
        now_ms - self.token_at > TOKEN_DAYS * 86_400_000
    }

    /// This state with a new device token.
    pub fn with_token(&self, token: &str, now_ms: i64) -> SyncState {
        SyncState { token: vault::seal(token), token_at: now_ms, ..self.clone() }
    }

    pub fn token(&self) -> String {
        vault::open(&self.token)
    }

    pub fn vault_key(&self) -> Result<Key, String> {
        crypto::key_from(&crypto::unb64(&vault::open(&self.key))?)
    }

    pub fn worker(&self) -> Worker {
        let mut w = Worker::new(&self.url, &self.token());
        w.epoch = self.epoch.max(1);
        w
    }
}

pub fn state_path() -> PathBuf {
    crate::store::data_dir().join("sync.json")
}

pub fn load_state() -> Option<SyncState> {
    let bytes = crate::lock::read(&state_path()).ok()??;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_state(s: &SyncState) -> Result<(), String> {
    crate::lock::write(&state_path(), serde_json::to_string_pretty(s).map_err(|e| e.to_string())?.as_bytes())
}

pub fn forget_state() {
    let _ = std::fs::remove_file(state_path());
}

pub fn device_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).map(|n| title_case(&n)).unwrap_or_else(|_| "This computer".into())
}

fn title_case(s: &str) -> String {
    if s.chars().any(|c| c.is_lowercase()) {
        return s.to_string();
    }
    let lower = s.to_lowercase();
    let mut c = lower.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

// --- items -------------------------------------------------------------------------------

/// One synced item as JSON, with its hash.
#[derive(Clone)]
pub struct Item {
    pub kind: &'static str,
    pub id: String,
    pub json: String,
    pub hash: String,
}

impl Item {
    fn key(&self) -> String {
        format!("{}/{}", self.kind, self.id)
    }
}

pub fn hash(json: &str) -> String {
    crypto::sha256_hex(json.as_bytes())[..24].to_string()
}

fn item<T: Serialize>(kind: &'static str, id: &str, v: &T) -> Item {
    let json = serde_json::to_string(v).unwrap_or_default();
    Item { kind, id: id.to_string(), hash: hash(&json), json }
}

pub const KINDS: &[&str] = &["host", "group", "key", "known", "snippet", "forward", "access"];

fn host_item(mut host: Host) -> Item {
    host.last_connected = 0;
    item("host", &host.id, &host)
}

/// Everything in `db` that syncs. Run-time fields (a forward's status) are left out.
pub fn items(db: &Db) -> Vec<Item> {
    let mut v = Vec::new();
    v.extend(db.hosts.iter().cloned().map(host_item));
    v.extend(db.groups.iter().map(|x| item("group", &x.id, x)));
    v.extend(db.keys.iter().map(|x| item("key", &x.id, x)));
    v.extend(db.known_hosts.iter().map(|x| item("known", &x.id, x)));
    v.extend(db.snippets.iter().map(|x| item("snippet", &x.id, x)));
    v.extend(db.port_forwards.iter().map(|x| {
        let mut p = x.clone();
        p.status = String::new();
        item("forward", &p.id, &p)
    }));
    v.extend(db.access.iter().map(|x| item("access", &x.id, x)));
    v
}

/// A change to make here, checked against the hash the item had when the cycle began.
#[derive(Clone, Debug)]
pub enum Change {
    Upsert { kind: String, id: String, json: String, expect: Option<String> },
    Delete { kind: String, id: String, expect: Option<String> },
}

fn current_hash(db: &Db, kind: &str, id: &str) -> Option<String> {
    items_of(db, kind).into_iter().find(|i| i.id == id).map(|i| i.hash)
}

fn items_of(db: &Db, kind: &str) -> Vec<Item> {
    items(db).into_iter().filter(|i| i.kind == kind).collect()
}

fn upsert_vec<T: for<'de> Deserialize<'de>>(list: &mut Vec<T>, id: &str, json: &str, id_of: impl Fn(&T) -> &str) -> Result<(), String> {
    let v: T = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match list.iter_mut().find(|x| id_of(x) == id) {
        Some(slot) => *slot = v,
        None => list.push(v),
    }
    Ok(())
}

/// Apply `changes` to `db`. Changes whose item moved on here since the cycle began are skipped
/// (this device's newer version is pushed next time). Returns how many were applied.
pub fn apply(db: &mut Db, changes: &[Change]) -> usize {
    let mut n = 0;
    for c in changes {
        match c {
            Change::Upsert { kind, id, json, expect } => {
                if current_hash(db, kind, id) != *expect {
                    continue;
                }
                let r = match kind.as_str() {
                    "host" => {
                        let last = db.host(id).map_or(0, |h| h.last_connected);
                        let r = upsert_vec::<Host>(&mut db.hosts, id, json, |x| &x.id);
                        if let Some(h) = db.hosts.iter_mut().find(|h| h.id == *id) {
                            h.last_connected = last;
                        }
                        r
                    }
                    "group" => upsert_vec::<Group>(&mut db.groups, id, json, |x| &x.id),
                    "key" => upsert_vec::<SshKey>(&mut db.keys, id, json, |x| &x.id),
                    "known" => upsert_vec::<KnownHost>(&mut db.known_hosts, id, json, |x| &x.id),
                    "snippet" => upsert_vec::<Snippet>(&mut db.snippets, id, json, |x| &x.id),
                    "access" => upsert_vec::<Access>(&mut db.access, id, json, |x| &x.id),
                    "forward" => {
                        let status = db.port_forwards.iter().find(|p| p.id == *id).map(|p| p.status.clone());
                        let r = upsert_vec::<PortForward>(&mut db.port_forwards, id, json, |x| &x.id);
                        if let (Some(s), Some(p)) = (status, db.port_forwards.iter_mut().find(|p| p.id == *id)) {
                            p.status = s;
                        }
                        r
                    }
                    _ => Err("unknown kind".into()),
                };
                if r.is_ok() {
                    n += 1;
                }
            }
            Change::Delete { kind, id, expect } => {
                if current_hash(db, kind, id) != *expect {
                    continue;
                }
                match kind.as_str() {
                    "host" => db.hosts.retain(|x| x.id != *id),
                    "group" => db.groups.retain(|x| x.id != *id),
                    "key" => db.keys.retain(|x| x.id != *id),
                    "known" => db.known_hosts.retain(|x| x.id != *id),
                    "snippet" => db.snippets.retain(|x| x.id != *id),
                    "forward" => db.port_forwards.retain(|x| x.id != *id),
                    "access" => db.access.retain(|x| x.id != *id),
                    _ => continue,
                }
                n += 1;
            }
        }
    }
    n
}

// --- one cycle ---------------------------------------------------------------------------

pub struct CycleOut {
    pub changes: Vec<Change>,
    pub cursor: i64,
    pub hashes: BTreeMap<String, String>,
    pub pulled: usize,
    pub pushed: usize,
    /// This device's public address as the server saw it (empty when unknown).
    pub ip: String,
}

/// Pull, merge, push. Runs on a background thread; touches nothing but the network.
pub fn cycle(w: &Worker, key: &Key, local: &[Item], cursor: i64, hashes: &BTreeMap<String, String>) -> Result<CycleOut, ApiError> {
    let mut hashes = hashes.clone();
    let mut cursor = cursor;
    // What this device holds now, as the cycle sees it: `kind/id` → (item, hash).
    let mut view: HashMap<String, Option<String>> = local.iter().map(|i| (i.key(), Some(i.hash.clone()))).collect();
    let by_key: HashMap<String, &Item> = local.iter().map(|i| (i.key(), i)).collect();
    let mut changes = Vec::new();
    let mut pulled = 0;
    let mut ip = String::new();

    loop {
        let v = w.get(&format!("/v1/items?since={}", cursor))?;
        let list = v.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default();
        if let Some(s) = v.get("ip").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            ip = s.to_string();
        }
        for r in &list {
            let kind = r.get("kind").and_then(|x| x.as_str()).unwrap_or("");
            let id = r.get("id").and_then(|x| x.as_str()).unwrap_or("");
            if !KINDS.contains(&kind) || id.is_empty() {
                continue;
            }
            let k = format!("{}/{}", kind, id);
            let deleted = r.get("deleted").and_then(|x| x.as_bool()).unwrap_or(false);
            let lhash = view.get(&k).cloned().flatten();
            let snap = hashes.get(&k).cloned();
            let changed_here = lhash != snap;
            if deleted {
                if lhash.is_none() {
                    hashes.remove(&k);
                } else if !changed_here {
                    changes.push(Change::Delete { kind: kind.into(), id: id.into(), expect: lhash.clone() });
                    view.insert(k.clone(), None);
                    hashes.remove(&k);
                    pulled += 1;
                }
                continue;
            }
            let blob = r.get("blob").and_then(|x| x.as_str()).unwrap_or("");
            let Ok(plain) = crypto::open(key, &k, blob) else {
                return Err(ApiError::Other("An item on the server could not be decrypted: this device has a different vault key.".into()));
            };
            let json = String::from_utf8_lossy(&plain).to_string();
            // Older clients still send their own last_connected timestamp.
            let rhash = if kind == "host" {
                host_item(serde_json::from_str(&json).map_err(|e| ApiError::Other(format!("Invalid synced server: {e}")))?).hash
            } else {
                hash(&json)
            };
            if lhash.as_deref() == Some(rhash.as_str()) {
                hashes.insert(k, rhash);
            } else if !changed_here {
                changes.push(Change::Upsert { kind: kind.into(), id: id.into(), json, expect: lhash.clone() });
                view.insert(k.clone(), Some(rhash.clone()));
                hashes.insert(k, rhash);
                pulled += 1;
            }
            // Changed on both sides: keep ours; it is pushed below.
        }
        cursor = v.get("rev").and_then(|x| x.as_i64()).unwrap_or(cursor);
        if !v.get("more").and_then(|x| x.as_bool()).unwrap_or(false) {
            break;
        }
    }

    // Push what differs from the last synced state.
    let mut out = Vec::new();
    let mut keys: Vec<String> = view.keys().cloned().collect();
    keys.extend(hashes.keys().filter(|k| !view.contains_key(*k)).cloned());
    for k in keys {
        let cur = view.get(&k).cloned().flatten();
        let snap = hashes.get(&k).cloned();
        if cur == snap {
            continue;
        }
        let (kind, id) = k.split_once('/').unwrap_or(("", ""));
        match (&cur, by_key.get(&k)) {
            (Some(h), Some(it)) if it.hash == *h => {
                out.push((json!({ "kind": kind, "id": id, "deleted": false, "blob": crypto::seal(key, &k, it.json.as_bytes()) }), k.clone(), Some(h.clone())));
            }
            (None, _) if snap.is_some() => {
                out.push((json!({ "kind": kind, "id": id, "deleted": true, "blob": "" }), k.clone(), None));
            }
            _ => {}
        }
    }
    let pushed = out.len();
    for chunk in out.chunks(200) {
        let body = json!({ "items": chunk.iter().map(|(v, _, _)| v.clone()).collect::<Vec<_>>() });
        w.post("/v1/items", &body)?;
        for (_, k, h) in chunk {
            match h {
                Some(h) => hashes.insert(k.clone(), h.clone()),
                None => hashes.remove(k),
            };
        }
    }
    Ok(CycleOut { changes, cursor, hashes, pulled, pushed, ip })
}

/// Make a new recovery key; the old one stops working.
pub fn renew_recovery(w: &Worker, key: &Key) -> Result<[u8; 20], ApiError> {
    let secret = crypto::random::<20>();
    let (auth, wrap) = crypto::recovery_parts(&secret);
    w.post("/v1/recovery", &json!({ "auth": auth, "wrapped": crypto::seal(&wrap, "recovery", key) }))?;
    Ok(secret)
}

/// Sign in a new device with the recovery key, and make it the main device if `main`.
pub fn recover(url: &str, recovery: &str, name: &str, main: bool) -> Result<SyncState, String> {
    let secret = crypto::recovery_parse(recovery)?;
    let w = Worker::new(url, "");
    w.ping()?;
    let (auth, wrap) = crypto::recovery_parts(&secret);
    let v = w.post("/v1/recover", &json!({ "auth": auth, "name": name, "master": main })).map_err(|e| e.to_string())?;
    let wrapped = v.get("wrapped").and_then(|x| x.as_str()).unwrap_or("");
    let key = crypto::key_from(&crypto::open(&wrap, "recovery", wrapped)?)?;
    let token = v.get("token").and_then(|x| x.as_str()).unwrap_or("");
    let device = v.get("device_id").and_then(|x| x.as_str()).unwrap_or("");
    Ok(SyncState::new(url, device, name, token, &key))
}

/// Ask for a new device token. The old one keeps working until the new one is first used, so
/// save the new one before using it. `Ok(None)` when the server is too old to rotate tokens.
pub fn rotate_token(w: &Worker) -> Result<Option<String>, ApiError> {
    match w.post("/v1/token", &json!({})) {
        Ok(v) => Ok(v.get("token").and_then(|t| t.as_str()).filter(|t| !t.is_empty()).map(String::from)),
        Err(ApiError::Other(e)) if e.contains("(HTTP 404)") => Ok(None),
        Err(e) => Err(e),
    }
}

/// Make device `to` the main device: the one that removes devices and renews the recovery key.
/// The recovery key proves it is the owner asking.
pub fn make_main(w: &Worker, recovery: &str, to: &str) -> Result<(), String> {
    let secret = crypto::recovery_parse(recovery)?;
    let (auth, _) = crypto::recovery_parts(&secret);
    w.post("/v1/master", &json!({ "auth": auth, "to": to })).map_err(|e| e.to_string())?;
    Ok(())
}

/// One device as the server lists it.
#[derive(Clone)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub created: i64,
    pub seen: i64,
    /// The main device: it removes devices and renews the recovery key, and only it can remove
    /// itself.
    pub main: bool,
}

pub fn devices(w: &Worker) -> Result<Vec<Device>, ApiError> {
    let v = w.get("/v1/devices")?;
    let main = v.get("master").and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ok(v.get("devices")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .map(|d| Device {
                    id: d.get("id").and_then(|x| x.as_str()).unwrap_or("").into(),
                    name: d.get("name").and_then(|x| x.as_str()).unwrap_or("").into(),
                    created: d.get("created").and_then(|x| x.as_i64()).unwrap_or(0),
                    seen: d.get("seen").and_then(|x| x.as_i64()).unwrap_or(0),
                    main: d.get("id").and_then(|x| x.as_str()) == Some(main.as_str()),
                })
                .collect()
        })
        .unwrap_or_default())
}

