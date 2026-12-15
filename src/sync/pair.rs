//! Adding a device. The device that is already signed in ("owner") opens a pairing slot and shows
//! its code (and a QR code holding the server address and the code). The new device ("joiner")
//! sends its public key with the code; the owner shows the joiner's name and a check code, the
//! user approves, and the owner sends the vault key sealed for that one key exchange. The server
//! makes the joiner's login token and hands it over with the sealed key.

use super::api::{ApiError, Worker};
use super::crypto::{self, Ephemeral, Key};
use super::SyncState;
use serde_json::json;

/// The text a QR code carries.
pub fn invite(url: &str, code: &str) -> String {
    format!("octerm://pair?u={}&c={}", encode(url), code)
}

/// The server address the way a person would type it: the workers.dev subdomain alone when it is
/// the usual address, else the address without `https://`.
pub fn short_server(url: &str) -> String {
    let host = url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
    let prefix = format!("{}.", super::WORKER_NAME);
    if let Some(rest) = host.strip_prefix(&prefix).and_then(|r| r.strip_suffix(".workers.dev")) {
        if !rest.contains('.') {
            return rest.to_string();
        }
    }
    host.to_string()
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{:02X}", b),
        })
        .collect()
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Read what the person typed or pasted: either an `octerm://pair` link in either field, or a
/// server (subdomain or address) plus a code. Returns (server address, code).
pub fn parse(server: &str, code: &str) -> Result<(String, String), String> {
    for s in [code.trim(), server.trim()] {
        if let Some(q) = s.strip_prefix("octerm://pair?") {
            let mut u = String::new();
            let mut c = String::new();
            for kv in q.split('&') {
                match kv.split_once('=') {
                    Some(("u", v)) => u = decode(v),
                    Some(("c", v)) => c = decode(v),
                    _ => {}
                }
            }
            if !u.is_empty() && !c.is_empty() {
                return Ok((super::api::normalize_url(&u), norm_code(&c)?));
            }
        }
    }
    if server.trim().is_empty() {
        return Err("Enter the sync server shown on your other device.".into());
    }
    Ok((super::api::normalize_url(server), norm_code(code)?))
}

pub fn norm_code(c: &str) -> Result<String, String> {
    let s: String = c.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_uppercase();
    if s.len() != 8 {
        return Err("The pairing code has 8 characters, like K7P4-QX9M.".into());
    }
    Ok(format!("{}-{}", &s[..4], &s[4..]))
}

// --- owner -------------------------------------------------------------------------------

pub fn start(w: &Worker) -> Result<(String, Ephemeral), ApiError> {
    let eph = crypto::ephemeral();
    let v = w.post("/v1/pair/start", &json!({ "pub": eph.public }))?;
    let code = v.get("code").and_then(|c| c.as_str()).unwrap_or("").to_string();
    Ok((code, eph))
}

pub enum Status {
    Waiting,
    Joined { name: String, public: String },
    Gone,
}

pub fn status(w: &Worker, code: &str) -> Result<Status, ApiError> {
    let v = w.get(&format!("/v1/pair/status?code={}", code))?;
    Ok(match v.get("state").and_then(|s| s.as_str()) {
        Some("waiting") => Status::Waiting,
        Some("joined") => Status::Joined {
            name: v.get("name").and_then(|s| s.as_str()).unwrap_or("A device").into(),
            public: v.get("pub").and_then(|s| s.as_str()).unwrap_or("").into(),
        },
        _ => Status::Gone,
    })
}

pub fn approve(w: &Worker, code: &str, mine: Ephemeral, joiner_pub: &str, key: &Key) -> Result<(), ApiError> {
    let owner_pub = mine.public.clone();
    let k = crypto::pair_key(mine, joiner_pub, &owner_pub, joiner_pub)?;
    let sealed = crypto::seal(&k, "pair", key);
    w.post("/v1/pair/approve", &json!({ "code": code, "pub": joiner_pub, "sealed": sealed }))?;
    Ok(())
}

pub fn deny(w: &Worker, code: &str) {
    let _ = w.post("/v1/pair/deny", &json!({ "code": code }));
}

// --- joiner ------------------------------------------------------------------------------

pub struct Joining {
    pub worker: Worker,
    pub code: String,
    pub mine: Ephemeral,
    pub owner_pub: String,
    pub check: String,
}

pub fn join(url: &str, code: &str, name: &str) -> Result<Joining, String> {
    let worker = Worker::new(url, "");
    worker.ping()?;
    // The owner's keys first: the post-quantum secret is encapsulated to them before joining.
    let hello = worker.post("/v1/pair/hello", &json!({ "code": code })).map_err(|e| match e {
        ApiError::Other(m) if m.contains("not found") => "The sync server is too old for this version of Octerm. Update it from the main device (Settings → Sync → Update sync server).".to_string(),
        e => e.to_string(),
    })?;
    let owner_pub = hello.get("owner_pub").and_then(|s| s.as_str()).unwrap_or("").to_string();
    let mine = crypto::ephemeral_for(&owner_pub)?;
    let v = worker.post("/v1/pair/join", &json!({ "code": code, "pub": mine.public, "name": name })).map_err(|e| e.to_string())?;
    if v.get("owner_pub").and_then(|s| s.as_str()) != Some(owner_pub.as_str()) {
        return Err("The pairing code changed while joining. Ask for a new code.".into());
    }
    let check = crypto::check_code(&owner_pub, &mine.public);
    Ok(Joining { worker, code: code.into(), mine, owner_pub, check })
}

pub enum Waited {
    Waiting(Joining),
    Done(SyncState),
}

/// Ask once whether the owner approved; on approval this finishes the join.
pub fn poll(j: Joining, name: &str) -> Result<Waited, String> {
    let v = j.worker.post("/v1/pair/result", &json!({ "code": j.code, "pub": j.mine.public })).map_err(|e| e.to_string())?;
    match v.get("state").and_then(|s| s.as_str()) {
        Some("waiting") => Ok(Waited::Waiting(j)),
        Some("done") => {
            let sealed = v.get("sealed").and_then(|s| s.as_str()).unwrap_or("");
            let token = v.get("token").and_then(|s| s.as_str()).unwrap_or("");
            let device = v.get("device_id").and_then(|s| s.as_str()).unwrap_or("");
            let my_pub = j.mine.public.clone();
            let k = crypto::pair_key(j.mine, &j.owner_pub, &j.owner_pub, &my_pub)?;
            let key = crypto::key_from(&crypto::open(&k, "pair", sealed)?)?;
            Ok(Waited::Done(SyncState::new(&j.worker.base, device, name, token, &key)))
        }
        _ => Err("The other device declined, or the code expired.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invites_parse_back() {
        let url = "https://octerm-sync.tomi.workers.dev";
        let inv = invite(url, "K7P4-QX9M");
        assert_eq!(parse("", &inv).unwrap(), (url.to_string(), "K7P4-QX9M".to_string()));
        assert_eq!(parse("tomi", "k7p4qx9m").unwrap(), (url.to_string(), "K7P4-QX9M".to_string()));
        assert_eq!(short_server(url), "tomi");
        assert_eq!(parse("127.0.0.1:8787", "K7P4 QX9M").unwrap().0, "http://127.0.0.1:8787");
        assert!(parse("tomi", "K7P4").is_err());
    }
}
