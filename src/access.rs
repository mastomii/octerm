//! The access log: one `Access` row each time this device opens a server (terminal, SFTP,
//! Files or a tunnel). Rows sync like servers do, so every device sees who opened what, from
//! where and when. The public address comes from the sync server, which sees it on every call.

use crate::conn::{Link, Target};
use crate::model::{now_ms, Access, Db};
use std::sync::Mutex;

/// How long rows are kept, and how many at most.
const KEEP_DAYS: i64 = 365;
const KEEP_MAX: usize = 5000;
/// A public address seen this recently is taken as the one a new session uses.
const FRESH_MS: i64 = 10 * 60 * 1000;

struct Me {
    id: String,
    name: String,
    ip: String,
    ip_at: i64,
}

static ME: Mutex<Option<Me>> = Mutex::new(None);

fn with_me<R>(f: impl FnOnce(&mut Me) -> R) -> R {
    let mut g = ME.lock().unwrap_or_else(|e| e.into_inner());
    let me = g.get_or_insert_with(|| Me { id: String::new(), name: crate::sync::device_name(), ip: String::new(), ip_at: 0 });
    f(me)
}

/// Who this device is in the log: its sync device id (empty without sync) and name.
pub fn set_device(id: &str, name: &str) {
    with_me(|m| {
        m.id = id.to_string();
        if !name.is_empty() {
            m.name = name.to_string();
        }
    });
}

pub fn device() -> (String, String) {
    with_me(|m| (m.id.clone(), m.name.clone()))
}

/// The public address the sync server just saw. Rows of this device opened in the last few
/// minutes without an address get it; returns true when a row changed.
pub fn set_public_ip(db: &mut Db, ip: &str) -> bool {
    if ip.is_empty() {
        return false;
    }
    let now = now_ms();
    let (id, name) = with_me(|m| {
        m.ip = ip.to_string();
        m.ip_at = now;
        (m.id.clone(), m.name.clone())
    });
    let mut changed = false;
    for a in db.access.iter_mut() {
        if a.public_ip.is_empty() && mine(a, &id, &name) && now - a.started < FRESH_MS {
            a.public_ip = ip.to_string();
            changed = true;
        }
    }
    changed
}

fn mine(a: &Access, id: &str, name: &str) -> bool {
    if !a.device_id.is_empty() || !id.is_empty() {
        a.device_id == id
    } else {
        a.device_name == name
    }
}

/// `user@address:port` and the jump route of a target.
fn describe(t: &Target) -> (String, String) {
    let user = if t.username.is_empty() { String::new() } else { format!("{}@", t.username) };
    let mut hops = Vec::new();
    let mut j = t.jump.as_deref();
    while let Some(h) = j {
        hops.push(h.address.clone());
        j = h.jump.as_deref();
    }
    hops.reverse();
    (format!("{}{}:{}", user, t.address, t.port), hops.join(" → "))
}

/// Record that this device opened `t`. Returns the row id (None when the log is off).
pub fn begin(db: &mut Db, t: &Target, kind: &str, link: &Link) -> Option<String> {
    if !db.settings.access_log {
        return None;
    }
    let now = now_ms();
    let (device_id, device_name, ip) = with_me(|m| (m.id.clone(), m.name.clone(), if now - m.ip_at < FRESH_MS { m.ip.clone() } else { String::new() }));
    let (address, via) = describe(t);
    let id = crate::model::new_id("acc");
    db.access.push(Access {
        id: id.clone(),
        host_id: t.host_id.clone(),
        host_label: t.label.clone(),
        address,
        via,
        kind: kind.to_string(),
        device_id,
        device_name,
        started: now,
        ended: 0,
        cut: false,
        local_ip: link.local.clone(),
        server_ip: link.server.clone(),
        public_ip: ip,
    });
    prune(db, now);
    Some(id)
}

/// Record that the session `id` ended.
pub fn end(db: &mut Db, id: &str) -> bool {
    match db.access.iter_mut().find(|a| a.id == id && a.ended == 0) {
        Some(a) => {
            a.ended = now_ms().max(a.started);
            true
        }
        None => false,
    }
}

/// At start-up nothing of this device can still be open: rows left open by a quit or crash
/// are closed and marked cut. Returns true when a row changed.
pub fn close_stale(db: &mut Db) -> bool {
    let (id, name) = device();
    let mut changed = false;
    for a in db.access.iter_mut() {
        if a.ended == 0 && mine(a, &id, &name) {
            a.ended = a.started;
            a.cut = true;
            changed = true;
        }
    }
    changed
}

/// Drop rows older than a year, and the oldest beyond the cap.
fn prune(db: &mut Db, now: i64) {
    db.access.retain(|a| now - a.started < KEEP_DAYS * 86_400_000);
    if db.access.len() > KEEP_MAX {
        db.access.sort_by_key(|a| a.started);
        let extra = db.access.len() - KEEP_MAX;
        db.access.drain(..extra);
    }
}

/// The address without its port, for display.
pub fn ip_only(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix('[') {
        return rest.split(']').next().unwrap_or(rest);
    }
    match s.rsplit_once(':') {
        Some((ip, port)) if port.chars().all(|c| c.is_ascii_digit()) && !ip.contains(':') => ip,
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        let mut db = Db::default();
        let jump: crate::model::Host = serde_json::from_value(serde_json::json!({ "id": "j", "label": "bastion", "address": "10.0.0.1" })).unwrap();
        let h: crate::model::Host = serde_json::from_value(serde_json::json!({ "id": "h", "label": "web", "address": "web.internal", "username": "deploy", "jump_host_id": "j" })).unwrap();
        db.hosts = vec![jump, h.clone()];
        Target::from_host(&db, &h)
    }

    /// One test: the device is process-wide.
    #[test]
    fn sessions_are_logged_with_route_and_addresses() {
        let mut db = Db::default();
        set_device("dev-1", "Laptop");
        let link = Link { local: "192.168.1.20:51515".into(), server: "10.0.0.1:22".into() };
        let id = begin(&mut db, &target(), "ssh", &link).expect("logged");
        let a = db.access[0].clone();
        assert_eq!(a.address, "deploy@web.internal:22");
        assert_eq!(a.via, "10.0.0.1");
        assert_eq!((a.device_id.as_str(), a.device_name.as_str()), ("dev-1", "Laptop"));
        assert_eq!(a.local_ip, "192.168.1.20:51515");
        assert!(set_public_ip(&mut db, "203.0.113.7"));
        assert_eq!(db.access[0].public_ip, "203.0.113.7");
        assert!(end(&mut db, &id));
        assert!(db.access[0].ended >= a.started);
        db.settings.access_log = false;
        assert!(begin(&mut db, &target(), "ssh", &link).is_none());

        // Rows left open by a quit or crash are closed as cut; other devices' rows are not.
        let mut db = Db::default();
        set_device("dev-2", "Desk");
        begin(&mut db, &target(), "sftp", &Link::default());
        db.access.push(Access { id: "other".into(), device_id: "dev-9".into(), started: 1, ..Default::default() });
        assert!(close_stale(&mut db));
        assert!(db.access[0].cut && db.access[0].ended > 0);
        assert_eq!(db.access[1].ended, 0, "another device's open session is left alone");
    }

    #[test]
    fn addresses_lose_their_port() {
        assert_eq!(ip_only("10.1.2.3:22"), "10.1.2.3");
        assert_eq!(ip_only("[2001:db8::1]:22"), "2001:db8::1");
        assert_eq!(ip_only("203.0.113.7"), "203.0.113.7");
        assert_eq!(ip_only("2001:db8::1"), "2001:db8::1");
    }
}
