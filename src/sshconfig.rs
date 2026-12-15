//! Import hosts from an OpenSSH client config (`~/.ssh/config`): Host, HostName, User, Port,
//! IdentityFile, ProxyJump, Compression, ForwardAgent, ServerAliveInterval and LocalForward.

use std::path::{Path, PathBuf};

#[derive(Default, Debug, Clone)]
pub struct Entry {
    pub alias: String,
    pub hostname: String,
    pub user: String,
    pub port: u16,
    pub identity: Option<PathBuf>,
    pub proxy_jump: String,
    pub compression: bool,
    pub forward_agent: bool,
    pub keepalive: u32,
}

pub fn default_path() -> PathBuf {
    home().join(".ssh").join("config")
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default()
}

fn expand(p: &str) -> PathBuf {
    let p = p.trim_matches('"');
    match p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        Some(rest) => home().join(rest),
        None => PathBuf::from(p),
    }
}

/// Parse a config file. Wildcard patterns (`*`, `?`, `!`) are skipped; `Host *` defaults are
/// applied to the other entries.
pub fn parse(path: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    let mut entries: Vec<Entry> = Vec::new();
    let mut defaults = Entry::default();
    let mut current: Vec<usize> = Vec::new();
    let mut in_default = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, val) = match line.split_once(|c: char| c.is_whitespace() || c == '=') {
            Some((k, v)) => (k.to_lowercase(), v.trim().trim_start_matches('=').trim().to_string()),
            None => continue,
        };
        if key == "host" {
            current.clear();
            in_default = false;
            for alias in val.split_whitespace() {
                if alias == "*" {
                    in_default = true;
                } else if !alias.contains(['*', '?', '!']) {
                    entries.push(Entry { alias: alias.to_string(), ..Default::default() });
                    current.push(entries.len() - 1);
                }
            }
            continue;
        }
        if key == "match" {
            current.clear();
            in_default = false;
            continue;
        }
        let apply = |e: &mut Entry| match key.as_str() {
            "hostname" => e.hostname = val.clone(),
            "user" => e.user = val.clone(),
            "port" => e.port = val.parse().unwrap_or(0),
            "identityfile" => {
                if e.identity.is_none() {
                    e.identity = Some(expand(&val));
                }
            }
            "proxyjump" => e.proxy_jump = val.clone(),
            "compression" => e.compression = val.eq_ignore_ascii_case("yes"),
            "forwardagent" => e.forward_agent = val.eq_ignore_ascii_case("yes"),
            "serveraliveinterval" => e.keepalive = val.parse().unwrap_or(0),
            _ => {}
        };
        if in_default {
            apply(&mut defaults);
        }
        for i in &current {
            apply(&mut entries[*i]);
        }
    }
    for e in entries.iter_mut() {
        if e.hostname.is_empty() {
            e.hostname = e.alias.clone();
        }
        if e.user.is_empty() {
            e.user = defaults.user.clone();
        }
        if e.port == 0 {
            e.port = if defaults.port != 0 { defaults.port } else { 22 };
        }
        if e.identity.is_none() {
            e.identity = defaults.identity.clone();
        }
        if e.keepalive == 0 {
            e.keepalive = defaults.keepalive;
        }
        e.compression |= defaults.compression;
        e.forward_agent |= defaults.forward_agent;
    }
    Ok(entries)
}
