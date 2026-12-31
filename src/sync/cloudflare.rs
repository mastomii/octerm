//! First-time set-up in the user's own Cloudflare account. The API token is used for this and
//! then forgotten: it creates (or reuses) a D1 database, writes this device and the recovery
//! record straight into it, uploads the worker with the database bound, and turns on its
//! workers.dev address.

use super::api::{Cloudflare, Worker};
use super::crypto::{self, Key};
use super::{DB_NAME, WORKER_JS, WORKER_NAME};
use serde_json::{json, Value};

/// The worker's schema, read out of `worker.js` so there is one copy.
pub fn schema() -> Vec<String> {
    let start = WORKER_JS.find("const SCHEMA = [").expect("schema in worker.js");
    let end = start + WORKER_JS[start..].find("];").expect("end of schema");
    WORKER_JS[start..end]
        .lines()
        .skip(1)
        .filter_map(|l| {
            let l = l.trim().trim_end_matches(',');
            l.strip_prefix('"').and_then(|l| l.strip_suffix('"')).map(|s| s.replace("\\\"", "\""))
        })
        .collect()
}

/// A brand-new sync space.
pub struct Fresh {
    pub device_id: String,
    pub token: String,
    pub key: Key,
    pub recovery: [u8; 20],
}

pub enum SetupError {
    /// Sync data is already there: join or restore instead (or erase it).
    Existing,
    Failed(String),
}

impl From<String> for SetupError {
    fn from(s: String) -> Self {
        SetupError::Failed(s)
    }
}

/// Run against the database through `q(sql, params) -> rows`.
pub fn bootstrap(q: &dyn Fn(&str, Vec<Value>) -> Result<Vec<Value>, String>, device_name: &str, wipe: bool) -> Result<Fresh, SetupError> {
    for s in schema() {
        q(&s, vec![])?;
    }
    if wipe {
        for s in ["DELETE FROM staged", "DELETE FROM recipients", "UPDATE vault SET epoch=1, job='', digest=''", "DELETE FROM items", "DELETE FROM devices", "DELETE FROM recovery", "DELETE FROM master", "DELETE FROM pending_tokens", "DELETE FROM pairing", "UPDATE meta SET v = 0 WHERE k = 'rev'"] {
            q(s, vec![])?;
        }
    }
    let rows = q("SELECT count(*) AS n FROM devices", vec![])?;
    let n = rows.first().and_then(|r| r.get("n")).and_then(|n| n.as_i64()).unwrap_or(0);
    if n > 0 {
        return Err(SetupError::Existing);
    }
    let key = crypto::new_key();
    let recovery = crypto::random::<20>();
    let token = crypto::token();
    let device_id = format!("dev-{}", &crypto::token()[..12]);
    let now = crate::model::now_ms();
    q(
        "INSERT INTO devices (id, name, token_hash, created, seen) VALUES (?, ?, ?, ?, ?)",
        vec![json!(device_id), json!(device_name), json!(crypto::sha256_hex(token.as_bytes())), json!(now), json!(now)],
    )?;
    q("INSERT OR REPLACE INTO master (id, device) VALUES (1, ?)", vec![json!(device_id)])?;
    let (auth, wrap) = crypto::recovery_parts(&recovery);
    q(
        "INSERT OR REPLACE INTO recovery (id, auth_hash, wrapped) VALUES (1, ?, ?)",
        vec![json!(crypto::sha256_hex(auth.as_bytes())), json!(crypto::seal(&wrap, "recovery", &key))],
    )?;
    Ok(Fresh { device_id, token, key, recovery })
}

pub struct Provisioned {
    pub url: String,
    pub account: String,
    pub fresh: Fresh,
}

/// The first account the token can see, or `prefer` if it is one of them.
fn account(cf: &Cloudflare, prefer: &str) -> Result<String, String> {
    let accounts = cf.get("/accounts")?;
    let ids: Vec<String> = accounts.as_array().map(|a| a.iter().filter_map(|x| x.get("id").and_then(|i| i.as_str()).map(String::from)).collect()).unwrap_or_default();
    if !prefer.is_empty() && ids.iter().any(|i| i == prefer) {
        return Ok(prefer.to_string());
    }
    ids.into_iter().next().ok_or_else(|| "The token cannot see any Cloudflare account. Give it access to your account.".to_string())
}

fn subdomain(cf: &Cloudflare, account: &str) -> Result<String, String> {
    cf.get(&format!("/accounts/{}/workers/subdomain", account))
        .ok()
        .and_then(|v| v.get("subdomain").and_then(|s| s.as_str()).map(String::from))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Your account has no workers.dev subdomain yet. Open Workers & Pages in the Cloudflare dashboard once to pick one, then try again.".to_string())
}

fn find_db(cf: &Cloudflare, account: &str) -> Result<Option<String>, String> {
    let list = cf.get(&format!("/accounts/{}/d1/database?name={}", account, DB_NAME))?;
    Ok(list.as_array().and_then(|a| a.iter().find(|d| d.get("name").and_then(|n| n.as_str()) == Some(DB_NAME))).and_then(|d| d.get("uuid")).and_then(|u| u.as_str()).map(String::from))
}

/// Upload `worker.js` bound to database `db` and serve it on workers.dev. Replaces the code of a
/// worker that is already there; the data lives in D1 and is not touched.
fn upload(cf: &Cloudflare, account: &str, db: &str) -> Result<(), String> {
    let meta = json!({
        "main_module": "worker.js",
        "compatibility_date": "2025-01-01",
        "bindings": [{ "type": "d1", "name": "DB", "id": db }],
    })
    .to_string();
    cf.put_multipart(
        &format!("/accounts/{}/workers/scripts/{}", account, WORKER_NAME),
        &[("metadata", "", "application/json", meta.as_bytes()), ("worker.js", "worker.js", "application/javascript+module", WORKER_JS.as_bytes())],
    )?;
    cf.send("POST", &format!("/accounts/{}/workers/scripts/{}/subdomain", account, WORKER_NAME), &json!({ "enabled": true, "previews_enabled": false }))?;
    Ok(())
}

fn worker_url(sub: &str) -> String {
    format!("https://{}.{}.workers.dev", WORKER_NAME, sub)
}

/// The protocol version of the worker this app carries (`const VERSION` in `cloud/worker.js`).
pub fn bundled_version() -> i64 {
    WORKER_JS
        .lines()
        .find_map(|l| l.trim().strip_prefix("const VERSION = ").and_then(|v| v.trim_end_matches(';').trim().parse().ok()))
        .unwrap_or(0)
}

/// Set everything up. `step` reports progress in plain words.
pub fn provision(token: &str, device_name: &str, wipe: bool, step: &dyn Fn(&str)) -> Result<Provisioned, SetupError> {
    let cf = Cloudflare::new(token);

    step("Checking the token…");
    let account = account(&cf, "")?;

    step("Finding your workers.dev address…");
    let sub = subdomain(&cf, &account)?;

    step("Preparing the database…");
    let db = match find_db(&cf, &account)? {
        Some(id) => id,
        None => cf
            .send("POST", &format!("/accounts/{}/d1/database", account), &json!({ "name": DB_NAME }))?
            .get("uuid")
            .and_then(|u| u.as_str())
            .map(String::from)
            .ok_or_else(|| "Cloudflare did not return the new database.".to_string())?,
    };
    let qpath = format!("/accounts/{}/d1/database/{}/query", account, db);
    let q = |sql: &str, params: Vec<Value>| -> Result<Vec<Value>, String> {
        let r = cf.send("POST", &qpath, &json!({ "sql": sql, "params": params }))?;
        Ok(r.as_array().and_then(|a| a.first()).and_then(|x| x.get("results")).and_then(|r| r.as_array()).cloned().unwrap_or_default())
    };
    let fresh = bootstrap(&q, device_name, wipe)?;

    step("Uploading the sync worker…");
    upload(&cf, &account, &db)?;

    step("Waiting for the worker to come online…");
    let url = worker_url(&sub);
    let w = Worker::new(&url, &fresh.token);
    let mut last = String::new();
    for _ in 0..30 {
        match w.get("/v1/devices") {
            Ok(_) => return Ok(Provisioned { url, account, fresh }),
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    Err(SetupError::Failed(format!("The worker did not come online in time ({}). Try again in a minute.", last)))
}

/// Replace the worker code of an existing sync server with the one this app carries, keeping its
/// database and every device signed in. `url` is the server this device syncs with; the token
/// has to belong to the Cloudflare account behind it.
pub fn update(token: &str, account_hint: &str, url: &str, step: &dyn Fn(&str)) -> Result<(), String> {
    let cf = Cloudflare::new(token);

    step("Checking the token…");
    let account = account(&cf, account_hint)?;
    let sub = subdomain(&cf, &account)?;
    let expected = worker_url(&sub);
    if super::api::normalize_url(url) != expected {
        return Err(format!(
            "This token is for another Cloudflare account: its sync address would be {}, but this computer syncs with {}. Make the token on the account you set sync up with.",
            pair_short(&expected),
            pair_short(url)
        ));
    }

    step("Finding the sync database…");
    let db = find_db(&cf, &account)?.ok_or_else(|| "This Cloudflare account has no Octerm sync database.".to_string())?;

    step("Uploading the new worker…");
    upload(&cf, &account, &db)?;

    step("Waiting for the new version…");
    let w = Worker::new(url, "");
    let want = bundled_version();
    let mut last = String::new();
    for _ in 0..30 {
        match w.version() {
            Ok(v) if v >= want => return Ok(()),
            Ok(v) => last = format!("still version {}", v),
            Err(e) => last = e,
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Err(format!("The new worker was uploaded but is not answering yet ({}). Try again in a minute.", last))
}

/// Delete the sync server from Cloudflare: the worker and its D1 database, with every synced
/// item, device and recovery key in it. Devices keep their own copies. `url` is the server this
/// device syncs with; the token has to belong to the account behind it.
pub fn destroy(token: &str, account_hint: &str, url: &str, step: &dyn Fn(&str)) -> Result<(), String> {
    let cf = Cloudflare::new(token);

    step("Checking the token…");
    let account = account(&cf, account_hint)?;
    let sub = subdomain(&cf, &account)?;
    let expected = worker_url(&sub);
    if super::api::normalize_url(url) != expected {
        return Err(format!(
            "This token is for another Cloudflare account: its sync address would be {}, but this computer syncs with {}. Make the token on the account you set sync up with.",
            pair_short(&expected),
            pair_short(url)
        ));
    }

    step("Deleting the worker…");
    let script = format!("/accounts/{}/workers/scripts/{}?force=true", account, WORKER_NAME);
    if let Err(e) = cf.delete(&script) {
        if !e.contains("10007") && !e.to_lowercase().contains("not found") {
            return Err(e);
        }
    }

    step("Deleting the sync database…");
    if let Some(db) = find_db(&cf, &account)? {
        cf.delete(&format!("/accounts/{}/d1/database/{}", account, db))?;
    }
    Ok(())
}

fn pair_short(url: &str) -> String {
    super::pair::short_server(url)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bundled_worker_has_a_version() {
        assert!(super::bundled_version() >= 2);
    }

    #[test]
    fn schema_is_read_from_the_worker() {
        let s = super::schema();
        assert!(s.len() >= 6);
        assert!(s.iter().any(|x| x.contains("CREATE TABLE IF NOT EXISTS items")));
    }
}

#[cfg(test)]
mod live {
    /// Reaches the real Cloudflare API over HTTPS with a made-up token: the TLS stack works and the
    /// refusal reads well. Needs the internet, so it only runs when asked (`cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn cloudflare_refuses_a_bad_token() {
        match super::provision("not-a-real-token", "Test", false, &|_| {}) {
            Err(super::SetupError::Failed(e)) => {
                eprintln!("{}", e);
                assert!(e.contains("Cloudflare"), "{}", e);
            }
            _ => panic!("a made-up token must be refused"),
        }
        let e = super::update("not-a-real-token", "", "https://octerm-sync.example.workers.dev", &|_| {}).unwrap_err();
        eprintln!("{}", e);
        assert!(e.contains("Cloudflare"), "{}", e);
        let e = super::destroy("not-a-real-token", "", "https://octerm-sync.example.workers.dev", &|_| {}).unwrap_err();
        assert!(e.contains("Cloudflare"), "{}", e);
    }
}
