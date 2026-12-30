//! End to end: the real `cloud/worker.js` on Node's SQLite (`cloud/devserver.mjs`), two devices,
//! set-up, pairing, merging, deletes, recovery and removing a device. Skipped locally without Node.

use super::api::{ApiError, Worker};
use super::*;
use crate::model::{Db, Host, Snippet};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

struct Server {
    child: Child,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn server() -> Option<Server> {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/cloud/devserver.mjs");
    let child = match Command::new("node").arg(script).arg("0").stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn() {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && std::env::var_os("CI").is_none() => return None,
        Err(e) => panic!("Could not start node {script}: {e}"),
    };
    // Own the child before checking readiness so a failed startup also kills and reaps it.
    let mut server = Server { child, url: String::new() };
    let stdout = server.child.stdout.take().expect("piped worker stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(BufReader::new(stdout).lines().next());
    });
    let line = rx.recv_timeout(std::time::Duration::from_secs(15))
        .expect("No startup response from cloud/devserver.mjs")
        .expect("cloud/devserver.mjs exited before listening. Check Node's SQLite support and stderr")
        .expect("Could not read worker startup response");
    let port = line.strip_prefix("listening ").and_then(|s| s.parse::<u16>().ok()).filter(|&p| p != 0)
        .unwrap_or_else(|| panic!("Unexpected worker startup response: {line:?}"));
    server.url = format!("http://127.0.0.1:{port}");
    Some(server)
}

/// Set up through the dev server's D1 query endpoint, the way `provision` does through Cloudflare.
fn bootstrap(url: &str, wipe: bool) -> Result<cloudflare::Fresh, cloudflare::SetupError> {
    let agent = api::agent();
    let q = |sql: &str, params: Vec<serde_json::Value>| -> Result<Vec<serde_json::Value>, String> {
        let mut r = agent.post(format!("{}/__d1/query", url)).send_json(serde_json::json!({ "sql": sql, "params": params })).map_err(|e| e.to_string())?;
        let v: serde_json::Value = r.body_mut().read_json().map_err(|e| e.to_string())?;
        Ok(v["result"][0]["results"].as_array().cloned().unwrap_or_default())
    };
    cloudflare::bootstrap(&q, "Desk", wipe)
}

fn host(id: &str, label: &str) -> Host {
    let mut h = Host::blank(22);
    h.id = id.into();
    h.label = label.into();
    h.address = format!("{}.example", id);
    h.password = "s3cret".into();
    h
}

struct Dev {
    db: Db,
    state: SyncState,
}

impl Dev {
    fn sync(&mut self) -> Result<(usize, usize), ApiError> {
        let key = self.state.vault_key().unwrap();
        let out = cycle(&self.state.worker(), &key, &items(&self.db), self.state.cursor, &self.state.hashes)?;
        apply(&mut self.db, &out.changes);
        self.state.cursor = out.cursor;
        self.state.hashes = out.hashes;
        Ok((out.pulled, out.pushed))
    }
}

#[test]
fn legacy_host_snapshots_preserve_unsynced_edits() {
    let mut db = Db::default();
    let mut h = host("h1", "web");
    h.last_connected = 123;
    let mut state = SyncState::default();
    state.hashes.insert("host/h1".into(), item("host", &h.id, &h).hash);
    db.hosts.push(h);
    db.hosts[0].port = 2222;
    assert!(!state.migrate_host_hashes(&db));
    db.hosts[0].port = 22;
    assert!(state.migrate_host_hashes(&db));
    db.hosts[0].last_connected = 456;
    assert_eq!(state.hashes["host/h1"], items(&db)[0].hash);
    assert!(!state.migrate_host_hashes(&db));
}

#[test]
fn sync_end_to_end() {
    let Some(srv) = server() else {
        eprintln!("node not found: skipping sync_end_to_end");
        return;
    };
    let fresh = match bootstrap(&srv.url, false) {
        Ok(f) => f,
        Err(_) => panic!("bootstrap failed"),
    };
    assert!(matches!(bootstrap(&srv.url, false), Err(cloudflare::SetupError::Existing)), "a second set-up must notice the data");

    let mut a = Dev { db: Db::default(), state: SyncState::new(&srv.url, &fresh.device_id, "Desk", &fresh.token, &fresh.key) };
    a.db.hosts.push(host("h1", "web"));
    a.db.hosts.push(host("h2", "db"));
    a.db.snippets.push(Snippet { id: "s1".into(), label: "uptime".into(), script: "uptime".into(), description: String::new(), created: 1, updated: 1 });
    assert_eq!(a.sync().unwrap(), (0, 3));
    assert_eq!(a.sync().unwrap(), (0, 0), "nothing left to do");

    // The server only ever holds sealed data.
    let raw = Worker::new(&srv.url, &fresh.token).get("/v1/items?since=0").unwrap();
    assert!(!raw.to_string().contains("s3cret") && !raw.to_string().contains("web.example"));

    // Pair a second device: it brings a host of its own.
    let owner = a.state.worker();
    let (code, owner_eph) = pair::start(&owner).unwrap();
    let joining = pair::join(&srv.url, &code, "Laptop").unwrap();
    let joiner_check = joining.check.clone();
    let joiner_pub = match pair::status(&owner, &code).unwrap() {
        pair::Status::Joined { name, public } => {
            assert_eq!(name, "Laptop");
            public
        }
        _ => panic!("the joiner should be waiting"),
    };
    assert_eq!(crypto::check_code(&owner_eph.public, &joiner_pub), joiner_check, "both screens show the same check code");
    let joining = match pair::poll(joining, "Laptop").unwrap() {
        pair::Waited::Waiting(j) => j,
        pair::Waited::Done(_) => panic!("not approved yet"),
    };
    pair::approve(&owner, &code, owner_eph, &joiner_pub, &a.state.vault_key().unwrap()).unwrap();
    let state_b = match pair::poll(joining, "Laptop").unwrap() {
        pair::Waited::Done(s) => s,
        pair::Waited::Waiting(_) => panic!("approved"),
    };
    assert_eq!(state_b.vault_key().unwrap(), a.state.vault_key().unwrap());
    assert!(pair::join(&srv.url, &code, "Again").is_err(), "a code works once");

    let mut b = Dev { db: Db::default(), state: state_b };
    b.db.hosts.push(host("h9", "laptop-only"));
    let (pulled, pushed) = b.sync().unwrap();
    assert_eq!((pulled, pushed), (3, 1));
    assert_eq!(b.db.hosts.len(), 3);
    assert_eq!(b.db.host("h1").unwrap().password, "s3cret", "secrets travel sealed and arrive whole");

    a.sync().unwrap();
    assert!(a.db.host("h9").is_some(), "the laptop's host reaches the desk");

    // An old snapshot and an ordinary connection on B must not overwrite an edit on A.
    let laptop = b.db.hosts.iter_mut().find(|h| h.id == "h1").unwrap();
    laptop.last_connected = 100;
    b.state.hashes.insert("host/h1".into(), item("host", &laptop.id, laptop).hash);
    assert!(b.state.migrate_host_hashes(&b.db));
    assert_eq!(b.sync().unwrap(), (0, 0));
    a.db.hosts.iter_mut().find(|h| h.id == "h1").unwrap().address = "new.example".into();
    assert_eq!(a.sync().unwrap(), (0, 1));
    b.db.hosts.iter_mut().find(|h| h.id == "h1").unwrap().last_connected = 200;
    assert_eq!(b.sync().unwrap(), (1, 0));
    assert_eq!(b.db.host("h1").unwrap().address, "new.example");
    assert_eq!(b.db.host("h1").unwrap().last_connected, 200);
    assert_eq!(a.sync().unwrap(), (0, 0));

    // A legacy device still sends its own timestamp with a real edit.
    let mut old = a.db.host("h1").unwrap().clone();
    old.last_connected = 300;
    old.label = "old-client-edit".into();
    let legacy = item("host", &old.id, &old);
    let out = cycle(&a.state.worker(), &fresh.key, &[legacy], a.state.cursor, &BTreeMap::from([("host/h1".into(), a.state.hashes["host/h1"].clone())])).unwrap();
    assert_eq!(out.pushed, 1);
    assert_eq!(b.sync().unwrap(), (1, 0));
    assert_eq!(b.db.host("h1").unwrap().label, "old-client-edit");
    assert_eq!(b.db.host("h1").unwrap().last_connected, 200);
    assert_eq!(b.sync().unwrap(), (0, 0));
    a.sync().unwrap();

    // The laptop's access log reaches the desk, sealed on the way.
    b.db.access.push(crate::model::Access {
        id: "acc1".into(),
        host_id: "h1".into(),
        host_label: "web".into(),
        address: "root@h1.example:22".into(),
        kind: "ssh".into(),
        device_id: b.state.device_id.clone(),
        device_name: "Laptop".into(),
        started: 10,
        local_ip: "192.168.7.7:50000".into(),
        public_ip: "198.51.100.23".into(),
        ..Default::default()
    });
    assert_eq!(b.sync().unwrap(), (0, 1));
    let raw = Worker::new(&srv.url, &fresh.token).get("/v1/items?since=0").unwrap().to_string();
    assert!(!raw.contains("198.51.100.23") && !raw.contains("192.168.7.7"), "addresses are sealed");
    a.sync().unwrap();
    let seen = a.db.access.iter().find(|x| x.id == "acc1").expect("the desk sees the laptop's access");
    assert_eq!((seen.device_name.as_str(), seen.public_ip.as_str()), ("Laptop", "198.51.100.23"));
    b.db.access[0].ended = 20;
    b.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(a.db.access[0].ended, 20, "the end of the session follows");

    // Edit on one side, delete on the other.
    b.db.hosts.iter_mut().find(|h| h.id == "h1").unwrap().label = "web-renamed".into();
    a.db.hosts.retain(|h| h.id != "h2");
    b.sync().unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    assert_eq!(a.db.host("h1").unwrap().label, "web-renamed");
    assert!(b.db.host("h2").is_none(), "a delete travels too");

    // Both sides change the same server: the one that syncs last wins, and they agree after.
    a.db.hosts.iter_mut().find(|h| h.id == "h1").unwrap().port = 2201;
    b.db.hosts.iter_mut().find(|h| h.id == "h1").unwrap().port = 2202;
    a.sync().unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(a.db.host("h1").unwrap().port, 2202);
    assert_eq!(b.db.host("h1").unwrap().port, 2202);

    // Restore on a third device with the recovery key.
    let words = crypto::recovery_text(&fresh.recovery);
    assert!(recover(&srv.url, "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", "Phone", false).is_err());
    let mut c = Dev { db: Db::default(), state: recover(&srv.url, &words, "Phone", false).unwrap() };
    c.sync().unwrap();
    assert_eq!(c.db.hosts.len(), 2);

    // The first device is the main device, and other devices cannot remove it or each other.
    let main_of = |w: &Worker| devices(w).unwrap().into_iter().find(|d| d.main).map(|d| d.id);
    assert_eq!(main_of(&c.state.worker()).as_deref(), Some(a.state.device_id.as_str()));
    assert_eq!(c.state.worker().version().unwrap(), cloudflare::bundled_version(), "the server runs the worker this app carries");

    // A server set up by an older worker has no main device recorded: the oldest device gets it.
    let d1 = |sql: &str| api::agent().post(format!("{}/__d1/query", srv.url)).send_json(serde_json::json!({ "sql": sql, "params": [] })).unwrap();
    d1("DELETE FROM master");
    assert_eq!(main_of(&c.state.worker()).as_deref(), Some(a.state.device_id.as_str()), "an updated server picks the first device");
    let del = |from: &SyncState, id: &str| from.worker().delete(&format!("/v1/devices/{}", id));
    assert!(del(&c.state, &a.state.device_id).is_err(), "a phone cannot remove the main device");
    assert!(del(&c.state, &b.state.device_id).is_err(), "only the main device removes others");
    assert!(del(&a.state, &a.state.device_id).is_err(), "the main device cannot leave while others sync");
    assert!(renew_recovery(&c.state.worker(), &c.state.vault_key().unwrap()).is_err(), "only the main device renews the key");
    assert!(pair::start(&c.state.worker()).is_err(), "only the main device adds devices");
    a.sync().unwrap();

    // Moving the main role takes the recovery key.
    assert!(make_main(&c.state.worker(), "AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA-AAAA", &c.state.device_id).is_err());
    make_main(&c.state.worker(), &words, &c.state.device_id).unwrap();
    assert_eq!(main_of(&a.state.worker()).as_deref(), Some(c.state.device_id.as_str()));
    assert!(del(&a.state, &c.state.device_id).is_err(), "the old main device lost its say");
    make_main(&a.state.worker(), &words, &a.state.device_id).unwrap();

    // A new recovery key replaces the old one.
    let renewed = renew_recovery(&a.state.worker(), &a.state.vault_key().unwrap()).unwrap();
    assert!(recover(&srv.url, &words, "Old key", false).is_err());
    let d = recover(&srv.url, &crypto::recovery_text(&renewed), "New key", true).unwrap();
    assert_eq!(main_of(&a.state.worker()).as_deref(), Some(d.device_id.as_str()), "restoring can take the main role");
    make_main(&d.worker(), &crypto::recovery_text(&renewed), &a.state.device_id).unwrap();

    // Rotating a token: the old one keeps working until the new one is first used, then stops.
    let old = a.state.clone();
    let lost = rotate_token(&a.state.worker()).unwrap().expect("a new token");
    assert!(old.worker().get("/v1/devices").is_ok(), "a reply lost on the way does not lock the device out");
    let fresh_token = rotate_token(&a.state.worker()).unwrap().expect("a new token");
    a.state = a.state.with_token(&fresh_token, crate::model::now_ms());
    assert!(!a.state.token_due(crate::model::now_ms()));
    a.sync().unwrap();
    assert!(matches!(old.worker().get("/v1/devices"), Err(ApiError::Unauthorized(_))), "the old token stops once the new one is used");
    assert!(matches!(Worker::new(&srv.url, &lost).get("/v1/devices"), Err(ApiError::Unauthorized(_))), "a replaced new token never works");

    // A device can always leave; the main device removes others, which locks them out.
    let list = devices(&a.state.worker()).unwrap();
    assert_eq!(list.len(), 4);
    del(&d, &d.device_id).unwrap();
    del(&a.state, &c.state.device_id).unwrap();
    assert!(matches!(c.sync(), Err(ApiError::Unauthorized(_))));

    // Starting over wipes the server.
    assert!(bootstrap(&srv.url, true).is_ok());
    assert!(matches!(a.sync(), Err(ApiError::Unauthorized(_))));
}

#[test]
fn guessing_is_rate_limited() {
    let Some(srv) = server() else {
        eprintln!("node not found: skipping guessing_is_rate_limited");
        return;
    };
    let w = Worker::new(&srv.url, "");
    let body = serde_json::json!({ "auth": "wrong", "name": "x" });
    for i in 0..10 {
        let e = w.post("/v1/recover", &body).unwrap_err().to_string();
        assert!(e.contains("does not match"), "attempt {}: {}", i + 1, e);
    }
    let e = w.post("/v1/recover", &body).unwrap_err().to_string();
    assert!(e.contains("Too many requests"), "{}", e);

    let thief = Worker::new(&srv.url, "made-up-token");
    for _ in 0..20 {
        assert!(matches!(thief.get("/v1/devices"), Err(ApiError::Unauthorized(_))));
    }
    let e = thief.get("/v1/devices").unwrap_err().to_string();
    assert!(e.contains("Too many requests"), "{}", e);
}
