//! Sample data for `--screenshot` runs: an in-memory vault that is never saved, plus staged
//! tabs and dialogs so each screen can be captured.

use crate::app::{App, Launch, Page, PendingAsk, TabKind};
use crate::conn::{Ask, SecretKind, Target};
use crate::model::*;
use crate::sftp::Entry;
use crate::sftpview::SftpTab;
use crate::termview::TermTab;

fn host(label: &str, addr: &str, user: &str, group: Option<&str>, tags: &[&str], os: &str, used_ago_min: i64) -> Host {
    let mut h = Host::blank(22);
    h.label = label.into();
    h.address = addr.into();
    h.username = user.into();
    h.group = group.map(|g| g.to_string());
    h.tags = tags.iter().map(|t| t.to_string()).collect();
    h.os = os.into();
    h.last_connected = if used_ago_min > 0 { now_ms() - used_ago_min * 60_000 } else { 0 };
    h
}

pub fn db() -> Db {
    let mut db = Db::default();
    let g = |id: &str, name: &str, user: &str| Group { id: id.into(), name: name.into(), parent: None, username: user.into(), port: 0, password: String::new(), key_id: None, jump_host_id: None, created: now_ms() };
    db.groups.push(g("g-prod", "Production", "deploy"));
    db.groups.push(g("g-stage", "Staging", "deploy"));
    db.groups.push(g("g-lab", "Home lab", "pi"));

    let mut k1 = crate::keys::generate("ED25519", "work-laptop", "tomi@work-laptop", "").unwrap_or_else(|_| blank_key());
    k1.created = now_ms() - 86_400_000 * 40;
    let k2 = crate::keys::generate("ECDSA-256", "ci-deploy", "ci@runner", "x").unwrap_or_else(|_| blank_key());
    let k1id = k1.id.clone();
    db.keys.push(k1);
    db.keys.push(k2);
    db.groups[0].key_id = Some(k1id.clone());

    let mut hosts = vec![
        host("web-01", "10.0.4.21", "deploy", Some("g-prod"), &["prod", "web"], "ubuntu", 12),
        host("web-02", "10.0.4.22", "deploy", Some("g-prod"), &["prod", "web"], "ubuntu", 600),
        host("db-primary", "10.0.6.10", "postgres", Some("g-prod"), &["prod", "postgres"], "debian", 1500),
        host("staging-api", "staging.internal", "deploy", Some("g-stage"), &["staging"], "rocky", 3000),
        host("pi-hole", "192.168.1.53", "pi", Some("g-lab"), &["homelab"], "raspbian", 0),
        host("Bastion", "bastion.example.net", "ops", None, &["prod", "jump"], "alpine", 30),
        host("Build runner", "ci.example.net", "runner", None, &["ci"], "arch", 240),
        host("Analytics", "analytics.example.net", "tomi", None, &["dev", "data"], "fedora", 9000),
        host("NAS", "192.168.1.20", "admin", None, &["homelab"], "freebsd", 0),
        host("Mail relay", "mx1.example.net", "root", None, &["prod"], "", 20000),
    ];
    hosts[5].key_id = Some(k1id.clone());
    hosts[6].key_id = Some(k1id);
    let bastion = hosts[5].id.clone();
    hosts[2].jump_host_id = Some(bastion.clone());
    hosts[0].jump_host_id = Some(bastion.clone());
    db.hosts = hosts;

    let kh = |h: &str, t: &str, fp: &str, days: i64| KnownHost { id: new_id("kh"), host: h.into(), port: 22, key_type: t.into(), key_base64: String::new(), fingerprint: fp.into(), added: now_ms() - days * 86_400_000 };
    db.known_hosts = vec![
        kh("10.0.4.21", "ssh-ed25519", "SHA256:p2QAMXNIC1TJYWeIOttrVc98/R1BUFWu3/LiyKgUfQM", 41),
        kh("10.0.4.22", "ssh-ed25519", "SHA256:7GQq2b0lVYyHqVxX3m5n1o1QJ0b0x8M8v5qQ3cK1u0E", 41),
        kh("bastion.example.net", "ecdsa-sha2-nistp256", "SHA256:Zx9K3m2bQ4QH0d1cW5cJ0o6uYp8l8b7qv7hN2c3jQ1Y", 120),
        kh("ci.example.net", "rsa-sha2-512", "SHA256:Hk1yq0B6m4m2V5w8m0YbqZ2f0hU7t2C9y3w5Kq1L8nA", 6),
        kh("192.168.1.53", "ssh-ed25519", "SHA256:Qe5Rk3wP7nB0Y2t8mV4c1xL9sH6dJ0aZ3uK7oF2gN5I", 300),
    ];

    let sn = |label: &str, desc: &str, script: &str| Snippet { id: new_id("snip"), label: label.into(), description: desc.into(), script: script.into(), created: now_ms(), updated: now_ms() };
    db.snippets = vec![
        sn("Restart a service", "systemd", "sudo systemctl restart {{service}}\nsudo systemctl status {{service}} --no-pager\n"),
        sn("Disk usage", "Largest folders under the current one", "du -h --max-depth=1 . | sort -hr | head -n 15\n"),
        sn("Follow app logs", "", "journalctl -u {{unit}} -f --since \"{{since}}\"\n"),
        sn("Docker cleanup", "Remove stopped containers and dangling images", "docker container prune -f\ndocker image prune -f\n"),
        sn("Who is listening", "", "sudo ss -tulpn\n"),
    ];

    let pf = |label: &str, host: &str, t: PfType, bp: u16, da: &str, dp: u16| PortForward { label: label.into(), host_id: host.into(), pf_type: t, bind_port: bp, dest_address: da.into(), dest_port: dp, ..PortForward::blank() };
    let db_host = db.hosts[2].id.clone();
    let web = db.hosts[0].id.clone();
    db.port_forwards = vec![
        pf("Postgres (prod)", &db_host, PfType::Local, 15432, "localhost", 5432),
        pf("Grafana", &web, PfType::Local, 3000, "10.0.9.4", 3000),
        pf("SOCKS via bastion", &bastion, PfType::Dynamic, 1080, "", 0),
        pf("Webhook tunnel", &web, PfType::Remote, 9000, "localhost", 8080),
    ];

    let log = |label: &str, host: &str, mins_ago: i64, dur_min: i64, bytes: u64, kind: &str| LogEntry {
        id: new_id("log"),
        host_id: host.into(),
        host_label: label.into(),
        kind: kind.into(),
        started: now_ms() - mins_ago * 60_000,
        ended: now_ms() - mins_ago * 60_000 + dur_min * 60_000,
        bytes,
    };
    db.logs = vec![
        log("web-01", &web, 12, 9, 182_330, "ssh"),
        log("Bastion", &bastion, 34, 21, 48_112, "ssh"),
        log("Windows PowerShell", "", 95, 4, 9_812, "local"),
        log("db-primary", &db_host, 1500, 42, 1_204_331, "ssh"),
        log("web-02", "", 1620, 6, 33_090, "ssh"),
        log("staging-api", "", 3000, 17, 77_104, "ssh"),
    ];

    // The access log, from three devices (the names match the sync demo).
    let acc = |label: &str, host: &str, addr: &str, via: &str, kind: &str, dev: (&str, &str), mins_ago: i64, dur_min: i64, local: &str, server: &str, public: &str| crate::model::Access {
        id: new_id("acc"),
        host_id: host.into(),
        host_label: label.into(),
        address: addr.into(),
        via: via.into(),
        kind: kind.into(),
        device_id: dev.0.into(),
        device_name: dev.1.into(),
        started: now_ms() - mins_ago * 60_000,
        ended: if dur_min < 0 { 0 } else { now_ms() - mins_ago * 60_000 + dur_min * 60_000 },
        cut: false,
        local_ip: local.into(),
        server_ip: server.into(),
        public_ip: public.into(),
    };
    let desk = ("dev-a", "Workstation");
    let laptop = ("dev-b", "ThinkPad X1");
    let phone = ("dev-c", "Pixel 8");
    db.access = vec![
        acc("web-01", &web, "deploy@10.0.4.21:22", "bastion.example.net", "ssh", desk, 3, -1, "192.168.1.24:53122", "203.0.113.10:22", "198.51.100.23"),
        acc("web-01", &web, "deploy@10.0.4.21:22", "bastion.example.net", "files", desk, 12, 9, "192.168.1.24:53090", "203.0.113.10:22", "198.51.100.23"),
        acc("Bastion", &bastion, "ops@bastion.example.net:22", "", "tunnel", laptop, 34, 21, "10.20.0.14:61844", "203.0.113.10:22", "192.0.2.77"),
        acc("db-primary", &db_host, "postgres@10.0.4.30:22", "bastion.example.net", "ssh", phone, 260, 5, "100.72.4.9:40122", "203.0.113.10:22", "203.0.113.200"),
        acc("db-primary", &db_host, "postgres@10.0.4.30:22", "bastion.example.net", "ssh", desk, 1500, 42, "192.168.1.24:50312", "203.0.113.10:22", "198.51.100.23"),
        acc("web-02", "", "deploy@10.0.4.22:22", "", "sftp", laptop, 1620, 6, "172.16.3.40:58711", "10.0.4.22:22", "192.0.2.77"),
    ];
    db
}

fn blank_key() -> SshKey {
    SshKey { id: new_id("key"), label: "key".into(), algorithm: "ED25519".into(), private: String::new(), public: String::new(), fingerprint: String::new(), passphrase: String::new(), encrypted: false, comment: String::new(), created: now_ms() }
}

const SESSION: &str = concat!(
    "Welcome to Ubuntu 24.04.1 LTS (GNU/Linux 6.8.0-49-generic x86_64)\r\n\r\n",
    "  System load:  0.08                Processes:             142\r\n",
    "  Usage of /:   41.2% of 78.62GB    Users logged in:       1\r\n",
    "  Memory usage: 23%                 IPv4 address for eth0: 10.0.4.21\r\n\r\n",
    "Last login: Tue Dec 15 09:12:44 2026 from 192.168.1.20\r\n",
    "\x1b[1;32mdeploy@web-01\x1b[0m:\x1b[1;34m~\x1b[0m$ systemctl status nginx --no-pager\r\n",
    "\x1b[1;32m●\x1b[0m nginx.service - A high performance web server and a reverse proxy server\r\n",
    "     Loaded: loaded (/lib/systemd/system/nginx.service; \x1b[1;32menabled\x1b[0m; preset: \x1b[1;32menabled\x1b[0m)\r\n",
    "     Active: \x1b[1;32mactive (running)\x1b[0m since Tue 2026-12-15 08:02:11 UTC; 1h 10min ago\r\n",
    "   Main PID: 1123 (nginx)\r\n",
    "      Tasks: 5 (limit: 9387)\r\n",
    "     Memory: 8.4M (peak: 9.1M)\r\n\r\n",
    "\x1b[1;32mdeploy@web-01\x1b[0m:\x1b[1;34m~\x1b[0m$ ls -la app/\r\n",
    "total 48\r\n",
    "drwxr-xr-x  7 deploy deploy 4096 Dec 15 08:01 \x1b[1;34m.\x1b[0m\r\n",
    "drwxr-x--- 12 deploy deploy 4096 Dec 14 18:22 \x1b[1;34m..\x1b[0m\r\n",
    "-rw-r--r--  1 deploy deploy  220 Dec 10 11:04 .env\r\n",
    "drwxr-xr-x  8 deploy deploy 4096 Dec 15 08:01 \x1b[1;34m.git\x1b[0m\r\n",
    "-rwxr-xr-x  1 deploy deploy 1873 Dec 12 16:40 \x1b[1;32mdeploy.sh\x1b[0m\r\n",
    "-rw-r--r--  1 deploy deploy  912 Dec 12 16:40 docker-compose.yml\r\n",
    "drwxr-xr-x  4 deploy deploy 4096 Dec 15 08:01 \x1b[1;34mreleases\x1b[0m\r\n",
    "lrwxrwxrwx  1 deploy deploy   21 Dec 15 08:01 \x1b[1;36mcurrent\x1b[0m -> releases/20261215\r\n\r\n",
    "\x1b[1;32mdeploy@web-01\x1b[0m:\x1b[1;34m~\x1b[0m$ docker ps --format 'table {{.Names}}\\t{{.Status}}'\r\n",
    "NAMES     STATUS\r\n",
    "api       Up 3 hours (healthy)\r\n",
    "worker    Up 3 hours\r\n",
    "redis     Up 5 days\r\n\r\n",
    "\x1b[1;32mdeploy@web-01\x1b[0m:\x1b[1;34m~\x1b[0m$ tail -n 3 /var/log/app/error.log\r\n",
    "2026-12-15 09:38:51 INFO  deploy 20261215 done in 41s\r\n",
    "2026-12-15 09:40:12 WARN  slow query on orders (812 ms)\r\n",
    "2026-12-15 09:41:02 ERROR upstream timed out while reading response header\r\n",
    "\x1b[1;32mdeploy@web-01\x1b[0m:\x1b[1;34m~\x1b[0m$ "
);

fn remote_entries() -> Vec<Entry> {
    let now = now_ms() / 1000;
    let e = |name: &str, dir: bool, size: u64, perm: u32, ago_h: i64| Entry { name: name.into(), path: format!("/home/deploy/{}", name), is_dir: dir, is_link: false, size, perm: Some(perm), mtime: now - ago_h * 3600 };
    vec![
        e(".ssh", true, 0, 0o040700, 900),
        e("app", true, 0, 0o040755, 2),
        e("backups", true, 0, 0o040750, 30),
        e("logs", true, 0, 0o040755, 1),
        e(".bashrc", false, 3_771, 0o100644, 9000),
        e("deploy.sh", false, 1_873, 0o100755, 70),
        e("docker-compose.yml", false, 912, 0o100644, 70),
        e("nginx.conf", false, 2_448, 0o100644, 300),
        e("release-20261215.tar.gz", false, 48_331_904, 0o100644, 2),
        e("README.md", false, 5_120, 0o100644, 400),
    ]
}

pub fn stage(app: &mut App, l: &Launch) {
    app.page = match l.page.as_str() {
        "keys" | "keychain" => Page::Keychain,
        "forwards" => Page::Forwards,
        "snippets" => Page::Snippets,
        "known" => Page::KnownHosts,
        "history" => Page::History,
        "history-access" => {
            app.v.history_tab = 1;
            Page::History
        }
        p if p.starts_with("settings") => {
            app.v.settings_section = match p {
                "settings-terminal" => 1,
                "settings-ssh" => 2,
                "settings-data" | "settings-data-lock" => 3,
                "settings-sync" | "settings-sync-on" | "settings-sync-member" | "settings-sync-old" => 4,
                "settings-about" => 5,
                _ => 0,
            };
            Page::Settings
        }
        "group" => {
            app.v.group = Some("g-prod".into());
            Page::Hosts
        }
        _ => Page::Hosts,
    };
    crate::access::set_device("dev-a", "Workstation");
    if l.page == "long" {
        app.db.hosts[0].label = "Apixo - Tencent SG [exp:2027-02-04] primary web node".into();
        app.v.group = app.db.hosts[0].group.clone().into();
    }
    if l.page == "collapsed" {
        app.db.settings.sidebar_hidden = true;
    }
    if l.page == "list" {
        app.db.settings.hosts_view = "list".into();
    }
    let s = app.db.settings.clone();
    // A few open sessions so the sidebar and tab strip are populated.
    if !l.tab.is_empty() {
        let long = l.page == "long";
        let first = if long { app.db.hosts[0].display_label() } else { "web-01".to_string() };
        let mut t = TermTab::demo(&first, "deploy@10.0.4.21", "ubuntu", SESSION.as_bytes(), &s);
        if long {
            t.conn = crate::termview::Conn::Connecting("Starting the shell…".into());
        }
        t.host_id = app.db.hosts[0].id.clone();
        t.target = Target::from_host(&app.db, &app.db.hosts[0].clone()).into();
        let id1 = push(app, TabKind::Term(Box::new(t)));
        let t2 = TermTab::demo("Bastion", "ops@bastion.example.net", "alpine", b"\x1b[1;36mops@bastion\x1b[0m:~$ ", &s);
        push(app, TabKind::Term(Box::new(t2)));
        let target = Target::from_host(&app.db, &app.db.hosts[0].clone());
        let mut sf = SftpTab::demo(target, "/home/deploy", remote_entries());
        if l.tab == "files" {
            sf.files = true;
            sf.clip = remote_entries().into_iter().filter(|e| e.name == "README.md").collect();
            sf.demo_edit("/home/deploy/docker-compose.yml");
            sf.demo_edit("/home/deploy/.env");
        }
        if l.dialog == "replace" {
            sf.demo_replace();
        }
        if l.dialog == "editor" || l.dialog == "editor-discard" {
            if l.dialog == "editor-discard" {
                sf.demo_editor("/home/deploy/.env", "WORKERS=4\n");
                sf.demo_discard();
            }
        }
        if l.dialog == "editor" {
            sf.demo_editor("/home/deploy/docker-compose.yml", "# Production stack\nservices:\n  api:\n    image: \"ghcr.io/acme/api:2026.12.15\"\n    restart: unless-stopped\n    environment:\n      - DATABASE_URL=${DATABASE_URL}\n      - WORKERS=4\n    ports:\n      - \"8080:8080\"\n    depends_on: [redis]\n  redis:\n    image: redis:7-alpine  # cache only\n    command: [\"redis-server\", \"--save\", \"\"]\n    healthcheck:\n      test: [\"CMD\", \"redis-cli\", \"ping\"]\n      interval: 10s\n      retries: 3\n    enabled: true\n");
        }
        let id3 = push(app, TabKind::Sftp(Box::new(sf)));
        app.active = Some(if l.tab == "sftp" || l.tab == "files" { id3 } else { id1 });
        if l.tab == "term" && l.dialog == "find" {
            if let Some(TabKind::Term(t)) = app.tabs.first_mut().map(|t| &mut t.kind) {
                t.find_open = true;
                t.find = "nginx".into();
            }
        }
        if l.dialog == "snippets" {
            if let Some(TabKind::Term(t)) = app.tabs.first_mut().map(|t| &mut t.kind) {
                t.side = true;
            }
        }
    }
    match l.dialog.as_str() {
        "host" | "host-login" | "host-advanced" => {
            let id = app.db.hosts[0].id.clone();
            app.edit_host(&id);
            if let Some(e) = app.v.host_editor.as_mut() {
                e.tab = match l.dialog.as_str() {
                    "host-login" => 1,
                    "host-advanced" => 2,
                    _ => 0,
                };
                e.tag_buf = if e.tab == 0 { "eu".into() } else { String::new() };
            }
        }
        "newhost" => app.new_host(),
        "palette" => app.v.palette = Some(crate::dialogs::CmdPalette { query: "web".into(), sel: 0 }),
        "key" => app.v.key_dialog = Some(crate::pages::KeyDialog { mode: crate::pages::KeyMode::Generate, label: "work-laptop".into(), kind: "ED25519".into(), comment: String::new(), pass: String::new(), pass2: String::new(), text: String::new(), save_pass: false, busy: false, error: String::new() }),
        "hostkey" | "changed" => {
            let (tx, rx) = tokio::sync::oneshot::channel();
            std::mem::forget(rx);
            app.asks.push_back(PendingAsk {
                ask: Ask::HostKey { host: "10.0.4.23".into(), port: 22, key_type: "ssh-ed25519".into(), key_b64: String::new(), fingerprint: "SHA256:3vYc5eP0Lw2kH8tQ1nR7mA4sD9fG6jK2zX5cV8bN1mQ".into() },
                reply: Some(tx),
                input: String::new(),
                remember: true,
                previous: if l.dialog == "changed" { Some("SHA256:p2QAMXNIC1TJYWeIOttrVc98/R1BUFWu3/LiyKgUfQM".into()) } else { None },
            });
        }
        "password" => {
            let (tx, rx) = tokio::sync::oneshot::channel();
            std::mem::forget(rx);
            app.asks.push_back(PendingAsk {
                ask: Ask::Secret { title: "Password for deploy@web-01".into(), prompt: "The server asks for the account password.".into(), secret: true, kind: SecretKind::Password },
                reply: Some(tx),
                input: "hunter22hunter".into(),
                remember: true,
                previous: None,
            });
        }
        "forward" => {
            let pf = app.db.port_forwards[0].clone();
            app.v.pf_editor = Some(crate::pages::PfEditor { bind_port: pf.bind_port.to_string(), dest_port: pf.dest_port.to_string(), pf, is_new: false, error: String::new() });
        }
        "snippet" => {
            let s0 = app.db.snippets[0].clone();
            app.v.snippet_editor = Some(crate::pages::SnippetEditor { s: s0, is_new: false });
        }
        "import" => app.open_ssh_import(),
        _ => {}
    }
    crate::syncview::demo(app, &l.page, &l.dialog);
    // The app lock: `--page locked|settings-data-lock`, `--dialog lock-set|lock-change|lock-off`.
    use crate::lockview::LockDialog;
    app.lock.demo_on = l.page == "settings-data-lock" || l.page == "locked" || matches!(l.dialog.as_str(), "lock-change" | "lock-off");
    app.lock.shown = l.page == "locked" || l.page == "lock-missing";
    app.lock.missing = l.page == "lock-missing";
    app.lock.dialog = match l.dialog.as_str() {
        "lock-set" => Some(LockDialog::Set { pw: "correct horse".into(), again: "correct hor".into(), error: "The two passwords differ.".into(), busy: false }),
        "lock-change" => Some(LockDialog::Change { old: "secret".into(), pw: String::new(), again: String::new(), error: String::new(), busy: false }),
        "lock-off" => Some(LockDialog::Off { pw: String::new(), error: String::new(), busy: false }),
        _ => None,
    };
    if app.lock.dialog.is_some() {
        app.page = Page::Settings;
        app.v.settings_section = 3;
    }
}

fn push(app: &mut App, kind: TabKind) -> u64 {
    let id = app.next_tab;
    app.next_tab += 1;
    app.tabs.push(crate::app::Tab { id, kind });
    id
}
