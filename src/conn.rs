//! Opening SSH connections. One code path serves the terminal, SFTP, port forwarding and
//! "export key to host": TCP (or a jump host's direct-tcpip channel), host key verification,
//! then authentication with a key, a password, the system agent or keyboard-interactive.
//! Anything that needs the user (an unknown host key, a password) is asked through `Asker`,
//! which the UI answers in a dialog.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, Handle};
use russh::keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg};

use crate::model::{Db, Host};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

// --- what to connect to -----------------------------------------------------------------

#[derive(Clone)]
pub struct KeyMat {
    pub id: String,
    pub label: String,
    pub private: String,
    pub passphrase: String,
}

/// Everything needed to open one connection, resolved from a host and its groups.
#[derive(Clone)]
pub struct Target {
    pub host_id: String,
    pub label: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub key: Option<KeyMat>,
    pub keepalive: u32,
    pub compression: bool,
    pub agent_forwarding: bool,
    pub pqc: bool,
    pub jump: Option<Box<Target>>,
}

impl Target {
    pub fn from_host(db: &Db, h: &Host) -> Target {
        Self::build(db, h, 0)
    }

    fn build(db: &Db, h: &Host, depth: usize) -> Target {
        let e = db.effective(h);
        let key = e.key_id.as_ref().and_then(|id| db.key(id)).map(|k| KeyMat {
            id: k.id.clone(),
            label: k.label.clone(),
            private: k.private.clone(),
            passphrase: k.passphrase.clone(),
        });
        let jump = if depth < 4 {
            e.jump_host_id
                .as_ref()
                .filter(|j| *j != &h.id)
                .and_then(|j| db.host(j))
                .map(|jh| Box::new(Self::build(db, jh, depth + 1)))
        } else {
            None
        };
        Target {
            host_id: h.id.clone(),
            label: h.display_label(),
            address: e.address.trim().to_string(),
            port: if e.port == 0 { 22 } else { e.port },
            username: e.username.trim().to_string(),
            password: e.password.clone(),
            key,
            keepalive: e.keepalive,
            compression: e.compression,
            agent_forwarding: e.agent_forwarding,
            pqc: db.settings.pqc_kex_enabled,
            jump,
        }
    }

    /// A target typed by hand: `user@host:port`.
    pub fn quick(spec: &str, db: &Db) -> Option<Target> {
        let spec = spec.trim().trim_start_matches("ssh ").trim();
        if spec.is_empty() || spec.contains(char::is_whitespace) {
            return None;
        }
        let (user, rest) = match spec.rsplit_once('@') {
            Some((u, r)) => (u.to_string(), r),
            None => (db.settings.default_username.clone(), spec),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse().ok()?),
            _ => (rest.to_string(), db.settings.default_port),
        };
        if host.is_empty() {
            return None;
        }
        Some(Target {
            host_id: String::new(),
            label: if user.is_empty() { host.clone() } else { format!("{}@{}", user, host) },
            address: host,
            port,
            username: user,
            password: String::new(),
            key: None,
            keepalive: db.settings.keepalive,
            compression: false,
            agent_forwarding: false,
            pqc: db.settings.pqc_kex_enabled,
            jump: None,
        })
    }
}

// --- asking the user --------------------------------------------------------------------

pub enum Ask {
    /// Verify a server key. The UI accepts known keys silently.
    HostKey { host: String, port: u16, key_type: String, key_b64: String, fingerprint: String },
    /// Text from the user: a username, a password, a key passphrase or a server prompt.
    Secret { title: String, prompt: String, secret: bool, kind: SecretKind },
}

#[derive(Clone, PartialEq, Debug)]
pub enum SecretKind {
    Username,
    Password,
    Passphrase(String),
    Interactive,
}

#[derive(Debug)]
pub enum Answer {
    Yes,
    No,
    /// Text and whether to remember it.
    Text(String, bool),
}

pub struct AskEnvelope {
    pub ask: Ask,
    pub reply: tokio::sync::oneshot::Sender<Answer>,
}

#[derive(Clone)]
pub struct Asker {
    tx: std::sync::mpsc::Sender<AskEnvelope>,
    ctx: egui::Context,
}

impl Asker {
    pub fn new(tx: std::sync::mpsc::Sender<AskEnvelope>, ctx: egui::Context) -> Self {
        Asker { tx, ctx }
    }

    pub async fn ask(&self, ask: Ask) -> Answer {
        let (reply, rx) = tokio::sync::oneshot::channel();
        if self.tx.send(AskEnvelope { ask, reply }).is_err() {
            return Answer::No;
        }
        self.ctx.request_repaint();
        rx.await.unwrap_or(Answer::No)
    }

}

// --- the client handler ----------------------------------------------------------------

/// A channel the server opened for a remote port forward: (channel, bound address, bound port).
pub type Forwarded = (Channel<client::Msg>, String, u32);

pub struct Client {
    host: String,
    port: u16,
    asker: Asker,
    verdict: Arc<Mutex<Option<String>>>,
    forwarded: Option<tokio::sync::mpsc::UnboundedSender<Forwarded>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            self.refuse("host certificates are not supported yet");
            return Ok(false);
        };
        let openssh = key.to_openssh().unwrap_or_default();
        let mut parts = openssh.split_whitespace();
        let key_type = parts.next().unwrap_or("").to_string();
        let key_b64 = parts.next().unwrap_or("").to_string();
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let ask = Ask::HostKey { host: self.host.clone(), port: self.port, key_type, key_b64, fingerprint };
        match self.asker.ask(ask).await {
            Answer::Yes => Ok(true),
            _ => {
                self.refuse("the host key was not trusted");
                Ok(false)
            }
        }
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<client::Msg>,
        connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        match &self.forwarded {
            Some(tx) => {
                reply.accept().await;
                let _ = tx.send((channel, connected_address.to_string(), connected_port));
            }
            None => reply.reject(russh::ChannelOpenFailure::AdministrativelyProhibited).await,
        }
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        channel: Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            #[cfg(windows)]
            {
                if let Ok(mut pipe) = tokio::net::windows::named_pipe::ClientOptions::new().open(r"\\.\pipe\openssh-ssh-agent") {
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut pipe).await;
                }
            }
            #[cfg(unix)]
            {
                if let Some(sock) = std::env::var_os("SSH_AUTH_SOCK") {
                    if let Ok(mut s) = tokio::net::UnixStream::connect(sock).await {
                        let _ = tokio::io::copy_bidirectional(&mut stream, &mut s).await;
                    }
                }
            }
            let _ = &mut stream;
        });
        Ok(())
    }
}

impl Client {
    fn refuse(&self, why: &str) {
        if let Ok(mut v) = self.verdict.lock() {
            *v = Some(why.to_string());
        }
    }
}

// --- connecting -------------------------------------------------------------------------

pub type Ssh = Handle<Client>;

/// The network ends of a connection, as `ip:port`: this computer's side and the server's.
/// Through a jump server these are the ends of the first hop.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Link {
    pub local: String,
    pub server: String,
}

/// A live connection. Jump connections are kept so their channels stay open.
pub struct Session {
    pub handle: Ssh,
    pub link: Link,
    _jumps: Vec<Ssh>,
    /// A password typed during this connection (so later connections of the same tab reuse it),
    /// and whether the user asked to save it.
    pub typed_password: Option<(String, bool)>,
    pub typed_passphrase: Option<(String, String, bool)>,
}

impl Session {
    pub async fn close(&self) {
        let _ = self.handle.disconnect(russh::Disconnect::ByApplication, "", "en").await;
    }
}

fn config(t: &Target) -> Arc<client::Config> {
    let mut pref = russh::Preferred::default();
    if !t.pqc {
        let pq = [
            russh::kex::MLKEM768X25519_SHA256,
            russh::kex::SNTRUP761X25519_SHA512,
            russh::kex::SNTRUP761X25519_SHA512_OPENSSH,
        ];
        let kex: Vec<_> = pref.kex.iter().filter(|k| !pq.contains(k)).cloned().collect();
        pref.kex = Cow::Owned(kex);
    }
    pref.compression = if t.compression {
        Cow::Owned(vec![russh::compression::ZLIB_LEGACY, russh::compression::ZLIB, russh::compression::NONE])
    } else {
        Cow::Owned(vec![russh::compression::NONE])
    };
    Arc::new(client::Config {
        keepalive_interval: if t.keepalive > 0 { Some(Duration::from_secs(t.keepalive as u64)) } else { None },
        keepalive_max: 3,
        inactivity_timeout: None,
        preferred: pref,
        nodelay: true,
        ..Default::default()
    })
}

/// Connect and authenticate. `progress` receives short status lines for the UI.
pub async fn connect(
    t: &Target,
    asker: &Asker,
    forwarded: Option<tokio::sync::mpsc::UnboundedSender<Forwarded>>,
    progress: &(dyn Fn(String) + Send + Sync),
) -> Result<Session, String> {
    let mut jumps = Vec::new();
    let (handle, link) = Box::pin(open(t, asker, forwarded, progress, &mut jumps)).await?;
    let mut s = Session { handle, link, _jumps: jumps, typed_password: None, typed_passphrase: None };
    authenticate(t, asker, &mut s, progress).await?;
    Ok(s)
}

async fn open(
    t: &Target,
    asker: &Asker,
    forwarded: Option<tokio::sync::mpsc::UnboundedSender<Forwarded>>,
    progress: &(dyn Fn(String) + Send + Sync),
    jumps: &mut Vec<Ssh>,
) -> Result<(Ssh, Link), String> {
    if t.address.is_empty() {
        return Err("The server has no address.".into());
    }
    let verdict = Arc::new(Mutex::new(None));
    let handler = Client { host: t.address.clone(), port: t.port, asker: asker.clone(), verdict: verdict.clone(), forwarded };
    let cfg = config(t);
    let why = |e: russh::Error| -> String {
        let v = verdict.lock().ok().and_then(|v| v.clone());
        match v {
            Some(v) => format!("Connection to {} refused: {}.", t.address, v),
            None => format!("Cannot connect to {}:{}: {}", t.address, t.port, e),
        }
    };
    if let Some(j) = &t.jump {
        progress(format!("Connecting to jump server {}…", j.label));
        let mut jt = (**j).clone();
        jt.pqc = t.pqc;
        let js = Box::pin(connect(&jt, asker, None, progress)).await?;
        progress(format!("Opening a tunnel to {}:{} through {}…", t.address, t.port, j.label));
        let ch = js
            .handle
            .channel_open_direct_tcpip(t.address.clone(), t.port as u32, "127.0.0.1", 0)
            .await
            .map_err(|e| format!("The jump server could not reach {}:{}: {}", t.address, t.port, e))?;
        let stream = ch.into_stream();
        progress(format!("Handshake with {}…", t.address));
        let h = tokio::time::timeout(CONNECT_TIMEOUT, client::connect_stream(cfg, stream, handler))
            .await
            .map_err(|_| format!("{} did not answer within 20 seconds.", t.address))?
            .map_err(why)?;
        let link = js.link.clone();
        jumps.push(js.handle);
        return Ok((h, link));
    }
    progress(format!("Connecting to {}:{}…", t.address, t.port));
    let addr = (t.address.clone(), t.port);
    // The socket is opened here rather than by russh so its two ends can be recorded.
    let dial = async {
        let sock = tokio::net::TcpStream::connect(addr).await.map_err(russh::Error::from)?;
        let _ = sock.set_nodelay(true);
        let link = Link {
            local: sock.local_addr().map(|a| a.to_string()).unwrap_or_default(),
            server: sock.peer_addr().map(|a| a.to_string()).unwrap_or_default(),
        };
        client::connect_stream(cfg, sock, handler).await.map(|h| (h, link))
    };
    let (h, link) = tokio::time::timeout(CONNECT_TIMEOUT, dial)
        .await
        .map_err(|_| format!("{}:{} did not answer within 20 seconds.", t.address, t.port))?
        .map_err(why)?;
    Ok((h, link))
}

async fn authenticate(t: &Target, asker: &Asker, s: &mut Session, progress: &(dyn Fn(String) + Send + Sync)) -> Result<(), String> {
    let mut user = t.username.clone();
    if user.is_empty() {
        match asker
            .ask(Ask::Secret {
                title: format!("Log in to {}", t.label),
                prompt: "Username".into(),
                secret: false,
                kind: SecretKind::Username,
            })
            .await
        {
            Answer::Text(u, _) if !u.trim().is_empty() => user = u.trim().to_string(),
            _ => return Err("Login cancelled.".into()),
        }
    }
    progress(format!("Authenticating as {}…", user));
    let h = &mut s.handle;
    let err = |e: russh::Error| format!("Authentication failed: {}", e);

    // 1. Key.
    if let Some(k) = &t.key {
        let mut pass = k.passphrase.clone();
        let mut attempts = 0;
        loop {
            match keys::decode_secret_key(&k.private, if pass.is_empty() { None } else { Some(pass.as_str()) }) {
                Ok(key) => {
                    let hash = h.best_supported_rsa_hash().await.map_err(err)?.flatten();
                    let r = h.authenticate_publickey(user.clone(), PrivateKeyWithHashAlg::new(Arc::new(key), hash)).await.map_err(err)?;
                    if r.success() {
                        return Ok(());
                    }
                    progress(format!("The key \"{}\" was not accepted.", k.label));
                    break;
                }
                Err(e) => {
                    // An encrypted key, or a wrong passphrase for one: ask (three tries).
                    let locked = matches!(e, keys::Error::KeyIsEncrypted) || !pass.is_empty();
                    if !locked || attempts >= 3 {
                        return Err(format!("Cannot read the key \"{}\": {}", k.label, e));
                    }
                    let prompt = if pass.is_empty() {
                        format!("Passphrase for key \"{}\"", k.label)
                    } else {
                        format!("Wrong passphrase. Passphrase for key \"{}\"", k.label)
                    };
                    match asker
                        .ask(Ask::Secret { title: "Unlock key".into(), prompt, secret: true, kind: SecretKind::Passphrase(k.id.clone()) })
                        .await
                    {
                        Answer::Text(p, remember) => {
                            pass = p.clone();
                            s.typed_passphrase = Some((k.id.clone(), p, remember));
                            attempts += 1;
                        }
                        _ => return Err("Login cancelled.".into()),
                    }
                }
            }
        }
    }

    // 2. Saved password.
    if !t.password.is_empty() && try_password(h, &user, &t.password).await.map_err(err)? {
        return Ok(());
    }

    // 3. Agent (only when nothing else was configured).
    if t.key.is_none() && t.password.is_empty() && agent_auth(h, &user).await {
        return Ok(());
    }

    // 4. Ask for a password.
    for attempt in 0..3 {
        let prompt = if attempt == 0 && t.password.is_empty() { format!("Password for {}@{}", user, t.address) } else { format!("Wrong password. Password for {}@{}", user, t.address) };
        match asker
            .ask(Ask::Secret { title: format!("Log in to {}", t.label), prompt, secret: true, kind: SecretKind::Password })
            .await
        {
            Answer::Text(p, remember) => {
                if try_password(h, &user, &p).await.map_err(err)? || interactive(h, &user, &p, asker, t).await.map_err(err)? {
                    s.typed_password = Some((p, remember));
                    return Ok(());
                }
            }
            _ => return Err("Login cancelled.".into()),
        }
    }
    Err(format!("{}@{} rejected the credentials.", user, t.address))
}

async fn try_password(h: &mut Ssh, user: &str, password: &str) -> Result<bool, russh::Error> {
    Ok(h.authenticate_password(user.to_string(), password.to_string()).await?.success())
}

/// Keyboard-interactive: answer password-looking prompts with `password`, ask for the rest.
async fn interactive(h: &mut Ssh, user: &str, password: &str, asker: &Asker, t: &Target) -> Result<bool, russh::Error> {
    use russh::client::KeyboardInteractiveAuthResponse as R;
    let mut resp = h.authenticate_keyboard_interactive_start(user.to_string(), None).await?;
    let mut used_password = false;
    for _ in 0..6 {
        match resp {
            R::Success => return Ok(true),
            R::Failure { .. } => return Ok(false),
            R::InfoRequest { name, instructions, prompts } => {
                let mut answers = Vec::new();
                for p in prompts {
                    let lower = p.prompt.to_lowercase();
                    if !used_password && lower.contains("password") {
                        answers.push(password.to_string());
                        used_password = true;
                    } else {
                        let title = if name.is_empty() { format!("{} asks", t.label) } else { name.clone() };
                        let prompt = if instructions.is_empty() { p.prompt.clone() } else { format!("{}\n{}", instructions, p.prompt) };
                        match asker.ask(Ask::Secret { title, prompt, secret: !p.echo, kind: SecretKind::Interactive }).await {
                            Answer::Text(v, _) => answers.push(v),
                            _ => return Ok(false),
                        }
                    }
                }
                resp = h.authenticate_keyboard_interactive_respond(answers).await?;
            }
        }
    }
    Ok(false)
}

/// Try every key the running agent offers.
async fn agent_auth(h: &mut Ssh, user: &str) -> bool {
    #[cfg(windows)]
    {
        if let Ok(agent) = keys::agent::client::AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await {
            if try_agent(h, user, agent).await {
                return true;
            }
        }
        if let Ok(agent) = keys::agent::client::AgentClient::connect_pageant().await {
            return try_agent(h, user, agent).await;
        }
        false
    }
    #[cfg(not(windows))]
    {
        match keys::agent::client::AgentClient::connect_env().await {
            Ok(agent) => try_agent(h, user, agent).await,
            Err(_) => false,
        }
    }
}

async fn try_agent<S>(h: &mut Ssh, user: &str, mut agent: keys::agent::client::AgentClient<S>) -> bool
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let Ok(ids) = agent.request_identities().await else { return false };
    let hash = h.best_supported_rsa_hash().await.ok().flatten().flatten();
    for id in ids {
        let keys::agent::AgentIdentity::PublicKey { key, .. } = id else { continue };
        if let Ok(r) = h.authenticate_publickey_with(user.to_string(), key, hash, &mut agent).await {
            if r.success() {
                return true;
            }
        }
    }
    false
}

/// Run one command on its own channel and collect stdout (used for OS detection and for
/// installing a public key).
pub async fn exec(h: &Ssh, command: &str) -> Result<(u32, String), String> {
    let mut ch = h.channel_open_session().await.map_err(|e| e.to_string())?;
    ch.exec(true, command).await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut code = 0;
    while let Some(msg) = ch.wait().await {
        match msg {
            ChannelMsg::Data { data } => out.extend_from_slice(&data),
            ChannelMsg::ExtendedData { data, .. } => out.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => code = exit_status,
            ChannelMsg::Close | ChannelMsg::Eof => {
                if matches!(msg, ChannelMsg::Close) {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok((code, String::from_utf8_lossy(&out).into_owned()))
}

/// Identify the remote OS from /etc/os-release (or uname).
pub async fn detect_os(h: &Ssh) -> Option<String> {
    let (_, out) = exec(h, "cat /etc/os-release 2>/dev/null || uname -s").await.ok()?;
    for line in out.lines() {
        if let Some(v) = line.strip_prefix("ID=") {
            return Some(v.trim_matches('"').to_lowercase());
        }
    }
    let first = out.lines().next()?.trim().to_lowercase();
    match first.as_str() {
        "darwin" => Some("macos".into()),
        "freebsd" | "openbsd" | "netbsd" | "linux" => Some(first),
        _ => None,
    }
}

/// The shared async runtime: two worker threads are plenty for interactive sessions.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    use std::sync::OnceLock;
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("octerm-io")
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}
