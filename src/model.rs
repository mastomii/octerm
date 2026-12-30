//! Data model. Everything lives in one local JSON file (see `store.rs`); secrets are sealed with
//! the operating system's user key before they are written. Field names stay compatible with
//! earlier files of this app (serde aliases where a field was renamed).

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn new_id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}-{:x}{:02x}", prefix, nanos, seq & 0xff)
}

fn d_true() -> bool {
    true
}
fn d_port() -> u16 {
    22
}
fn d_font_size() -> f32 {
    14.0
}
fn d_scrollback() -> u32 {
    10_000
}
fn d_emul() -> String {
    "xterm-256color".into()
}
fn d_font() -> String {
    "Cascadia Mono".into()
}
fn d_scheme() -> String {
    "Octerm".into()
}
fn d_theme() -> String {
    "dark".into()
}
fn d_cursor() -> String {
    "block".into()
}
fn d_line_height() -> f32 {
    1.2
}
fn d_view() -> String {
    "grid".into()
}
fn d_shell() -> String {
    if cfg!(windows) { "powershell" } else { "default" }.into()
}
fn d_ka() -> u32 {
    30
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct HostSort {
    #[serde(default = "d_by")]
    pub by: String,
    #[serde(default)]
    pub reverse: bool,
}
fn d_by() -> String {
    "Label".into()
}
impl Default for HostSort {
    fn default() -> Self {
        HostSort { by: d_by(), reverse: false }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Settings {
    /// "dark" | "light" | "system"
    #[serde(default = "d_theme")]
    pub theme: String,
    #[serde(default = "d_font")]
    pub font_family: String,
    #[serde(default = "d_font_size")]
    pub font_size: f32,
    #[serde(default = "d_line_height")]
    pub line_height: f32,
    #[serde(default = "d_scrollback")]
    pub scrollback: u32,
    #[serde(default = "d_scheme")]
    pub color_scheme: String,
    #[serde(default = "d_emul")]
    pub terminal_emulation_type: String,
    /// "block" | "bar" | "underline"
    #[serde(default = "d_cursor")]
    pub cursor_style: String,
    #[serde(default = "d_true")]
    pub cursor_blink: bool,
    #[serde(default = "d_true")]
    pub keywords_highlighting: bool,
    #[serde(default = "d_true")]
    pub detect_os: bool,
    #[serde(default)]
    pub right_click_to_paste: bool,
    #[serde(default)]
    pub copy_on_select: bool,
    #[serde(default = "d_true")]
    pub visual_bell: bool,
    /// The side menu is folded away.
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default)]
    pub auto_update: bool,
    #[serde(default)]
    pub option_is_meta: bool,
    #[serde(default)]
    pub brighten_bold_text: bool,
    #[serde(default = "d_true")]
    pub pqc_kex_enabled: bool,
    #[serde(default = "d_port")]
    pub default_port: u16,
    #[serde(default)]
    pub default_username: String,
    #[serde(default = "d_ka")]
    pub keepalive: u32,
    #[serde(default = "d_true")]
    pub session_logs: bool,
    /// Record who opened which server, from which device and address (synced when sync is on).
    #[serde(default = "d_true")]
    pub access_log: bool,
    /// With an app password: lock after this many idle minutes (0: never).
    #[serde(default = "d_lock_minutes")]
    pub lock_minutes: u32,
    #[serde(default = "d_true")]
    pub confirm_close: bool,
    #[serde(default = "d_shell")]
    pub local_shell: String,
    #[serde(default)]
    pub host_sort: HostSort,
    /// "grid" | "list"
    #[serde(default = "d_view")]
    pub hosts_view: String,
}

impl Default for Settings {
    fn default() -> Self {
        serde_json::from_str("{}").expect("settings defaults")
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    /// Defaults inherited by hosts of the group (and of its sub-groups) when theirs are empty.
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub key_id: Option<String>,
    #[serde(default)]
    pub jump_host_id: Option<String>,
    #[serde(default)]
    pub created: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub address: String,
    #[serde(default = "d_port")]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Plain text in memory, sealed on disk.
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub key_id: Option<String>,
    /// Connect through this host first (ProxyJump).
    #[serde(default)]
    pub jump_host_id: Option<String>,
    #[serde(default)]
    pub startup_command: String,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    #[serde(default)]
    pub agent_forwarding: bool,
    #[serde(default = "d_ka")]
    pub keepalive: u32,
    #[serde(default)]
    pub compression: bool,
    /// Terminal colour scheme for this host; empty = the app default.
    #[serde(default)]
    pub color_scheme: String,
    /// Detected operating system id ("ubuntu", "debian", "alpine", …).
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub last_connected: i64,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub updated: i64,
}

impl Host {
    pub fn blank(port: u16) -> Host {
        let now = now_ms();
        Host {
            id: new_id("host"),
            label: String::new(),
            address: String::new(),
            port,
            username: String::new(),
            group: None,
            tags: Vec::new(),
            password: String::new(),
            key_id: None,
            jump_host_id: None,
            startup_command: String::new(),
            env: Vec::new(),
            agent_forwarding: false,
            keepalive: d_ka(),
            compression: false,
            color_scheme: String::new(),
            os: String::new(),
            notes: String::new(),
            last_connected: 0,
            created: now,
            updated: now,
        }
    }

    pub fn display_label(&self) -> String {
        if !self.label.trim().is_empty() {
            self.label.trim().to_string()
        } else if !self.username.is_empty() {
            format!("{}@{}", self.username, self.address)
        } else {
            self.address.clone()
        }
    }

    pub fn endpoint(&self) -> String {
        let mut s = String::new();
        if !self.username.is_empty() {
            s.push_str(&self.username);
            s.push('@');
        }
        s.push_str(&self.address);
        if self.port != 22 {
            s.push_str(&format!(":{}", self.port));
        }
        s
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SshKey {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// "ED25519" | "ECDSA" | "RSA"
    #[serde(default)]
    pub algorithm: String,
    /// OpenSSH (or PEM/PPK) private key text. Sealed on disk.
    #[serde(default)]
    pub private: String,
    /// OpenSSH public key line.
    #[serde(default)]
    pub public: String,
    #[serde(default)]
    pub fingerprint: String,
    /// Saved passphrase (optional). Sealed on disk.
    #[serde(default)]
    pub passphrase: String,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub created: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct KnownHost {
    pub id: String,
    pub host: String,
    pub port: u16,
    pub key_type: String,
    /// Base64 of the public key blob.
    pub key_base64: String,
    pub fingerprint: String,
    #[serde(default)]
    pub added: i64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub script: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub updated: i64,
}

impl Snippet {
    /// `{{name}}` placeholders in order of first use.
    pub fn variables(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let s = &self.script;
        let mut i = 0;
        while let Some(start) = s[i..].find("{{") {
            let a = i + start + 2;
            if let Some(end) = s[a..].find("}}") {
                let name = s[a..a + end].trim().to_string();
                if !name.is_empty() && !out.contains(&name) && !name.contains(char::is_whitespace) {
                    out.push(name);
                }
                i = a + end + 2;
            } else {
                break;
            }
        }
        out
    }

    pub fn render(&self, values: &[(String, String)]) -> String {
        let mut s = self.script.clone();
        for (k, v) in values {
            s = s.replace(&format!("{{{{{}}}}}", k), v);
        }
        s
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum PfType {
    Local,
    Remote,
    Dynamic,
}

impl PfType {
    pub fn name(&self) -> &'static str {
        match self {
            PfType::Local => "Local",
            PfType::Remote => "Remote",
            PfType::Dynamic => "Dynamic",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct PortForward {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub host_id: String,
    pub pf_type: PfType,
    /// Local: address on this computer. Remote: address on the server. Dynamic: local SOCKS bind.
    #[serde(default = "d_bind")]
    pub bind_address: String,
    #[serde(default = "d_bind_port")]
    pub bind_port: u16,
    /// Local: target reached from the server. Remote: target reached from this computer.
    #[serde(default = "d_dest")]
    pub dest_address: String,
    #[serde(default = "d_dest_port")]
    pub dest_port: u16,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub status: String,
}
fn d_bind() -> String {
    "127.0.0.1".into()
}
fn d_bind_port() -> u16 {
    8080
}
fn d_dest() -> String {
    "localhost".into()
}
fn d_dest_port() -> u16 {
    80
}

impl PortForward {
    pub fn blank() -> Self {
        PortForward {
            id: new_id("pf"),
            label: String::new(),
            host_id: String::new(),
            pf_type: PfType::Local,
            bind_address: d_bind(),
            bind_port: d_bind_port(),
            dest_address: d_dest(),
            dest_port: d_dest_port(),
            auto_start: false,
            status: String::new(),
        }
    }

    pub fn summary(&self) -> String {
        match self.pf_type {
            PfType::Local => format!("{}:{} → {}:{}", self.bind_address, self.bind_port, self.dest_address, self.dest_port),
            PfType::Remote => format!("server {}:{} → {}:{}", self.bind_address, self.bind_port, self.dest_address, self.dest_port),
            PfType::Dynamic => format!("SOCKS5 on {}:{}", self.bind_address, self.bind_port),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: String,
    #[serde(default)]
    pub host_id: String,
    #[serde(default)]
    pub host_label: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub started: i64,
    #[serde(default)]
    pub ended: i64,
    #[serde(default)]
    pub bytes: u64,
}

/// One opening of a server, by any device: the access log. Synced (end-to-end encrypted) so
/// every device sees every device's access; transcripts stay in `LogEntry` on this computer.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct Access {
    pub id: String,
    #[serde(default)]
    pub host_id: String,
    #[serde(default)]
    pub host_label: String,
    /// `user@address:port` as dialled.
    #[serde(default)]
    pub address: String,
    /// Jump servers on the way, nearest first, joined by " → ".
    #[serde(default)]
    pub via: String,
    /// "ssh" (terminal), "sftp", "files" or "tunnel".
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub started: i64,
    /// 0 while open.
    #[serde(default)]
    pub ended: i64,
    /// The session ended without Octerm closing it (the app quit or crashed).
    #[serde(default)]
    pub cut: bool,
    /// This computer's end of the connection (`ip:port`).
    #[serde(default)]
    pub local_ip: String,
    /// The server's end as dialled (`ip:port`); the jump server's when there is one.
    #[serde(default)]
    pub server_ip: String,
    /// This device's public address as the sync server saw it, when known.
    #[serde(default)]
    pub public_ip: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Db {
    #[serde(default = "d_ver")]
    pub version: u32,
    #[serde(default)]
    pub hosts: Vec<Host>,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub keys: Vec<SshKey>,
    #[serde(default)]
    pub known_hosts: Vec<KnownHost>,
    #[serde(default)]
    pub snippets: Vec<Snippet>,
    #[serde(default)]
    pub port_forwards: Vec<PortForward>,
    #[serde(default)]
    pub logs: Vec<LogEntry>,
    #[serde(default)]
    pub access: Vec<Access>,
    #[serde(default)]
    pub settings: Settings,
}
fn d_lock_minutes() -> u32 {
    15
}
fn d_ver() -> u32 {
    2
}

impl Default for Db {
    fn default() -> Self {
        serde_json::from_str("{}").expect("db defaults")
    }
}

impl Db {
    pub fn host(&self, id: &str) -> Option<&Host> {
        self.hosts.iter().find(|h| h.id == id)
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn key(&self, id: &str) -> Option<&SshKey> {
        self.keys.iter().find(|k| k.id == id)
    }

    pub fn group_name(&self, id: &Option<String>) -> String {
        id.as_ref().and_then(|g| self.group(g)).map(|g| g.name.clone()).unwrap_or_default()
    }

    /// The group chain from `id` up to the root (nearest first). Cycles are cut.
    pub fn group_chain(&self, id: &Option<String>) -> Vec<&Group> {
        let mut out = Vec::new();
        let mut cur = id.clone();
        while let Some(g) = cur.as_ref().and_then(|g| self.group(g)) {
            if out.iter().any(|x: &&Group| x.id == g.id) || out.len() > 16 {
                break;
            }
            out.push(g);
            cur = g.parent.clone();
        }
        out
    }

    /// "Parent / Child" path of a group.
    pub fn group_path(&self, id: &Option<String>) -> String {
        let chain = self.group_chain(id);
        chain.iter().rev().map(|g| g.name.as_str()).collect::<Vec<_>>().join(" / ")
    }

    /// Host settings with empty fields filled from its groups and the app defaults.
    pub fn effective(&self, h: &Host) -> Host {
        let mut e = h.clone();
        for g in self.group_chain(&h.group) {
            if e.username.is_empty() && !g.username.is_empty() {
                e.username = g.username.clone();
            }
            if e.password.is_empty() && !g.password.is_empty() {
                e.password = g.password.clone();
            }
            if e.key_id.is_none() && g.key_id.is_some() {
                e.key_id = g.key_id.clone();
            }
            if e.jump_host_id.is_none() && g.jump_host_id.is_some() {
                e.jump_host_id = g.jump_host_id.clone();
            }
            if e.port == 0 && g.port != 0 {
                e.port = g.port;
            }
        }
        if e.username.is_empty() {
            e.username = self.settings.default_username.clone();
        }
        if e.port == 0 {
            e.port = self.settings.default_port.max(1);
        }
        e
    }

    /// Hosts in the order chosen in settings.
    pub fn sorted_hosts(&self) -> Vec<&Host> {
        let mut v: Vec<&Host> = self.hosts.iter().collect();
        match self.settings.host_sort.by.as_str() {
            "Address" => v.sort_by_key(|h| h.address.to_lowercase()),
            "Date" => v.sort_by_key(|h| h.created),
            "Recent" => v.sort_by_key(|h| std::cmp::Reverse(h.last_connected)),
            _ => v.sort_by_key(|h| h.display_label().to_lowercase()),
        }
        if self.settings.host_sort.reverse {
            v.reverse();
        }
        v
    }

    /// All hosts below `group` (including sub-groups).
    pub fn hosts_in_tree(&self, group: &str) -> usize {
        self.hosts.iter().filter(|h| self.group_chain(&h.group).iter().any(|g| g.id == group)).count()
    }
}
